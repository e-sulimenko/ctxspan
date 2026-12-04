# Обзор проекта ctxspan

> Полное описание проекта для людей, которые не знакомы с деталями разработки, но должны понять: что это, зачем нужно, какие преимущества даёт и как будет работать.
>
> **Рабочее имя продукта:** ctxspan. **Репозиторий на GitHub:** graph-ai. **Статус:** v0.8 закрыта — live крупные стеки ([V0.8.md](V0.8.md)). v0.7 закрыта — **готово к продакшену**.

---

## 1. Резюме

**ctxspan** — это инструмент, который автоматически анализирует программный проект (репозиторий с исходным кодом) и строит **граф знаний**: карту связей между функциями, API-эндпоинтами, таблицами базы данных, очередями сообщений, переменными окружения и другими элементами системы.

Граф отдаётся **AI-агентам** — программам вроде Cursor, Claude Code и аналогов — через стандартный протокол **MCP** (Model Context Protocol). Агент задаёт структурированный вопрос («кто вызывает эту функцию?», «что пострадает, если удалить колонку в БД?») и получает короткий JSON-ответ вместо того, чтобы перебирать десятки файлов через поиск по тексту.

**Ключевая идея:** большинство существующих инструментов отвечают на вопрос «кто вызывает эту функцию?». ctxspan хочет отвечать и на другой: **«что может сломаться, если изменить колонку в базе данных, переменную окружения или топик Kafka?»**

**Позиционирование:** ctxspan — не замена IDE и не конкурент Cursor. Это дополнительный слой, который даёт агенту **системные связи** поверх кода: HTTP-маршрут → обработчик → таблица → очередь → другой сервис.

---

## 2. Контекст: почему это нужно

### 2.1. Как сейчас работают AI-агенты с кодом

Когда разработчик просит AI-ассистента разобраться в большом проекте, агент обычно действует так:

1. Ищет текст по всему репозиторию (grep, ripgrep).
2. Открывает найденные файлы.
3. Снова ищет, снова открывает файлы.
4. Пытается восстановить цепочку связей вручную.

На репозитории порядка **15 000 файлов и 3 миллионов строк кода** такой подход:

- **сжигает контекст** — у модели ограниченный «объём памяти» на один запрос;
- **даёт шум** — поиск по тексту находит совпадения, но не различает «вызов функции» и «упоминание в комментарии»;
- **не видит систему целиком** — связь между HTTP-эндпоинтом и таблицей в PostgreSQL в коде не всегда очевидна даже человеку.

### 2.2. Что уже есть на рынке и чего не хватает

| Подход | Сильные стороны | Слабые стороны |
|--------|-----------------|----------------|
| **Поиск по тексту** (grep) | Быстро, просто | Нет понимания структуры, много лишних результатов |
| **Семантический поиск** (embeddings, RAG) | Находит код «по смыслу» («где авторизация JWT?») | Плохо показывает цепочки зависимостей |
| **Граф кода** (GraphLens, codegraph и др.) | Показывает, кто кого вызывает | Видит только код; не связывает с БД, очередями, env |
| **Ручная документация** (C4, Backstage) | Богатая бизнес-семантика | Быстро устаревает, требует ручной поддержки |

**Пробел, который закрывает ctxspan:** мало open source инструментов, которые **автоматически** связывают элементы разных слоёв системы в одну цепочку:

```
POST /users → функция create_user() → таблица users → топик user.created → сервис email → …
```

### 2.3. Когда граф реально полезен

| Размер проекта | Польза |
|----------------|--------|
| Менее ~30 000 строк | Низкая — проще читать код напрямую |
| 100 000–500 000 строк | Заметная — «кто вызывает?», «можно ли удалить?», зависимости |
| Monorepo (backend + frontend + shared) | Высокая — особенно при связях между языками и сервисами |

---

## 3. Что такое ctxspan

### 3.1. Определение

**ctxspan** — это:

- **CLI-утилита** (командная строка), написанная на Rust, устанавливается одной командой;
- **MCP-сервер**, который подключается к Cursor и другим агентам;
- **Индексатор**, который сканирует репозиторий и сохраняет граф в локальную базу SQLite (`.ctxspan/graph.db`).

Название расшифровывается как **context span** — «короткий пролёт контекста»: агент получает не весь репозиторий, а только нужный фрагмент графа (десятки узлов вместо тысяч строк кода).

### 3.2. Чем ctxspan не является

| | Типичный граф кода | ctxspan (целевое состояние) |
|---|-------------------|----------------------------|
| **Область** | Только исходный код | Код + инфраструктура (API, БД, очереди, env) |
| **Роль** | Отдельный индексатор | Слой поверх Cursor, не замена IDE |
| **Хранение** | Часто Neo4j (отдельный сервер) | SQLite в `.ctxspan/graph.db` |
| **Языки на старте** | Много сразу | Поэтапно: Rust → TypeScript → React |
| **Семантический поиск** | Иногда встроен | Делегируется Cursor; граф дополняет, не заменяет |

### 3.3. Откуда взялась идея

1. Изучался проект [GraphLens](https://github.com/Neko1313/graphlens) — граф зависимостей кода + MCP для LLM.
2. Вывод: идея **граф + MCP + экономия контекста** верная, но клонировать GraphLens не нужно — около 80% его кода уходит на поддержку множества языков, Neo4j, визуализацию.
3. Следующий шаг: не только **граф кода**, а **граф всей системы** — связи между кодом, API, базой данных, очередями и конфигурацией.
4. Проект оформился как **ctxspan**.

GraphLens используется как **архитектурный референс**, не как цель «сделать то же самое».

---

## 4. Для кого этот продукт

### 4.1. Целевые пользователи (в порядке приоритета)

1. **Разработчик с AI-агентом** (Cursor, Claude Code и т.д.) — подключает MCP и задаёт вопросы по коду и системе без ручного grep по всему репозиторию.

2. **Автор и команда проекта** — используют инструмент на своих проектах каждый день (dogfooding: «кормить собственную собаку» — применять продукт на себе, а не только продавать другим).

3. **Platform-инженер** (с версии v0.2) — интересует «радиус поражения» (blast radius): что сломается, если изменить схему БД, env-переменную или топик очереди.

**Не целевая аудитория на первых версиях:** enterprise-продажи, SDK для вендоров агентов.

### 4.2. Типичные вопросы, на которые должен отвечать продукт

**Уровень кода (v0.1):**
- Кто вызывает эту функцию?
- Кого вызывает эта функция?
- Где ещё используется этот тип?
- Можно ли безопасно удалить этот struct?

**Уровень системы (v0.2+):**
- Что сломается, если удалить колонку `user_id` из таблицы `users`?
- Какой код читает переменную окружения `JWT_SECRET`?
- Куда уходит запрос `POST /users` — до базы данных и очереди?
- Кто публикует в топик Kafka `user.created`?
- Кто слушает очередь RabbitMQ `email.send`?

**Уровень full-stack (v0.3):**
- Что происходит при нажатии кнопки Submit на форме регистрации — от React-компонента до БД?

---

## 5. Как это работает

### 5.1. Общая схема

```
Репозиторий с кодом
        ↓
   Индексация (ctxspan index)
        ↓
   Парсеры и извлекатели
        ↓
   Граф (узлы + рёбра)
        ↓
   SQLite (.ctxspan/graph.db)
        ↓
   MCP-сервер (ctxspan serve)
        ↓
   AI-агент в Cursor задаёт вопрос
        ↓
   Короткий JSON-ответ (до 50 узлов)
        ↓
   Агент открывает только нужные файлы
```

### 5.2. Основные понятия

**Узел (node)** — одна сущность в графе: функция, файл, таблица БД, HTTP-маршрут, Kafka-топик, React-компонент, переменная окружения.

**Ребро (edge)** — связь между узлами: «вызывает», «читает из таблицы», «обрабатывает HTTP-запрос», «публикует в очередь».

**Извлекатель (extractor)** — модуль, который из исходного кода или конфигурационных файлов автоматически находит узлы и рёбра. Например, извлекатель Axum находит связь между маршрутом `POST /users` и функцией-обработчиком.

**Уверенность (confidence)** — число от 0.0 до 1.0, показывающее, насколько надёжно установлена связь. Если связь найдена эвристически (не явно), confidence будет ниже.

**Источник (provenance)** — откуда взялась связь: файл, строка, имя извлекателя. Нужно для отладки и для того, чтобы агент мог проверить результат.

**Advisory mode (режим подсказки)** — инструмент не гарантирует полноту и никогда не говорит «безопасно удалить». Он говорит «возможно затронуто N узлов» и показывает степень уверенности.

### 5.3. Слои архитектуры

Каждый слой добавляет данные поверх предыдущего:

| Слой | Название | Что даёт | Когда |
|------|----------|----------|-------|
| L0 | Синтаксис | Символы, импорты, позиции в файле (через tree-sitter) | v0.1 |
| L1 | Семантика | Разрешение ссылок, граф вызовов | v0.1 |
| L2 | Фреймворки | Express, NestJS, GraphQL, React | v0.3 |
| L3 | Платформа | PostgreSQL, MongoDB, env | v0.2–v0.3 |
| L4 | Runtime | Traces, metrics | будущее |

### 5.4. Типы узлов (целевой набор)

**Код:** File, Module, Function, Method, Class, Interface, Trait, Type, Const, Macro

**Фронтенд:** ReactComponent, Hook, Route (client-side)

**API:** HttpRoute, GrpcService, GraphQLOperation, OpenAPISpec

**Данные:** SqlTable, SqlColumn, Migration, ClickHouseTable, MaterializedView

**Сообщения:** KafkaTopic, RabbitMQQueue, RabbitMQExchange, EventType

**Конфиг:** EnvVar, FeatureFlag, ConfigKey

**Инфраструктура:** DockerService, K8sDeployment, TerraformResource

### 5.5. Типы связей (целевой набор)

**Внутри кода:** IMPORTS, CALLS, REFERENCES, IMPLEMENTS, EXTENDS, DEFINES

**Между доменами:** HANDLES (маршрут → обработчик), READS, WRITES, PUBLISHES, CONSUMES, RENDERS (компонент → дочерний), USES_HOOK

### 5.6. Пример ответа агенту

Запрос: «Кто вызывает функцию `process_order`?»

```json
{
  "symbol": "process_order",
  "callers": [
    { "name": "checkout", "path": "src/api/checkout.rs", "line": 88, "confidence": 0.95 },
    { "name": "retry_order", "path": "src/jobs/retry.rs", "line": 34, "confidence": 0.92 }
  ],
  "partial": false
}
```

Агент открывает 2 файла вместо поиска по всему репозиторию.

### 5.7. Пример системного запроса (v0.2)

Запрос «что может сломаться, если изменить колонку в БД, env или топик Kafka?» — ключевой сценарий ctxspan. Подробные примеры графа, цепочек связей и формата ответа — в разделах [5.13](#513-примеры-как-выглядит-граф), [5.14](#514-как-строится-системная-цепочка) и [5.15](#515-blast-radius-как-формируется-ответ).

### 5.8. Рекомендуемый pipeline для пользователя

ctxspan не заменяет Cursor, а работает в связке:

1. **Cursor** — семантический поиск по репозиторию (embeddings в IDE).
2. **ctxspan MCP** — callers, neighbors, blast_radius (структурные связи).
3. **Агент** — открывает только нужные файлы по `path` и `line`.

Для v0.1 достаточно шагов 2–3 на Rust-коде.

### 5.9. Команды CLI

| Команда | Назначение |
|---------|------------|
| `ctxspan index [PATH]` | Просканировать репозиторий, построить граф |
| `ctxspan find NAME` | Найти символ по имени |
| `ctxspan callers NAME` | Кто вызывает функцию |
| `ctxspan callees NAME` | Кого вызывает функция |
| `ctxspan references NAME` | Все использования символа |
| `ctxspan stats` | Статистика узлов и рёбер и возраст индекса |
| `ctxspan blast-radius NODE` | Что может задеть изменение |
| `ctxspan route-to-data ROUTE` | Маршрут или GraphQL-операция → данные |
| `ctxspan env-usage NAME` | Кто читает env (имя, не значение) |
| `ctxspan coverage` | Дыры: маршрут без HANDLES, таблица без READS/WRITES |
| `ctxspan shared NAME` | Один topic/route/env в нескольких графах |
| `ctxspan boundaries NAME` | IMPORTS через границу pkg/crate/mod |
| `ctxspan span --text TEXT` | Пакет по якорям из текста. Пустой stdout, если якорей нет |
| `ctxspan watch [PATH]` | Инкрементальный index при изменении файлов |
| `ctxspan visualize [PATH]` | Страница графа на `127.0.0.1`; `--no-open` не открывает браузер |
| `ctxspan setup` | Бинарник в PATH, плагин OpenCode и MCP |
| `ctxspan serve` | MCP-сервер, stdio |
| `ctxspan check FILE.json` | Сравнить граф с эталоном (для CI) |

Конфигурация — файл `ctxspan.yaml` в корне индексируемого репозитория.

### 5.10. MCP-инструменты для агента

**v0.1 — граф кода:**

| Tool | Что делает |
|------|------------|
| `find` | Найти символ по имени / типу / пути |
| `callers` | Кто вызывает функцию |
| `callees` | Кого вызывает функция |
| `references` | Все ссылки на символ |
| `neighbors` | Соседи на N шагов по графу |
| `stats` | Сколько узлов и рёбер |

**v0.2 — системный граф:**

| Tool | Что делает |
|------|------------|
| `blast_radius` | Что может пострадать от изменения узла |
| `route_to_data` | HTTP route или GraphQL → handler → данные |
| `env_usage` | Какой код читает env-переменную |
| `coverage` | Маршрут без HANDLES, таблица без READS/WRITES, gql без RESOLVES |
| `shared` | Один topic, route или env id в нескольких графах |
| `boundaries` | Кто импортирует pkg/crate/mod и что импортирует он |

`get_context` нет. Вопрос без имени символа, маршрута, env или пути граф не разбирает. В OpenCode пакет до модели собирает CLI `ctxspan span`, не MCP.

### 5.11. Технический стек

| Компонент | Выбор | Зачем |
|-----------|-------|-------|
| Язык | Rust | Один статический бинарник, быстрая работа, без зависимости от Python/Node |
| CLI | clap | Стандарт для Rust CLI |
| Парсинг | tree-sitter | Универсальный парсер AST для разных языков |
| Разрешение ссылок | tree-sitter (v0.1), rust-analyzer при необходимости | Определение, какая именно функция вызывается |
| Хранение | SQLite + petgraph | SQLite — persistence на диске; petgraph — быстрые обходы в памяти |
| MCP | rmcp (официальный Rust SDK) | Протокол подключения к Cursor |
| Свежесть | `ctxspan watch` (crate `notify`) | Повторный инкрементальный index после правок. В ответах старше часа стоит `stale` |
| Лицензия | MIT OR Apache-2.0 | Стандарт для open source в Rust-экосистеме |

### 5.12. Принципы проектирования

1. **Один бинарник** — `cargo install`, без Python, Neo4j и других внешних зависимостей.
2. **80–90% точности достаточно** — идеальный компилятор не цель; пропуски помечаются confidence.
3. **MCP-first** — основной интерфейс для агентов; CLI — для отладки.
4. **Плагины** — каждый язык или фреймворк = отдельный crate.
5. **Инкрементальность** (v0.2) — пересчёт только изменённых файлов по hash содержимого.
6. **Ограниченные ответы** — по умолчанию не больше 50 узлов, чтобы не перегружать контекст агента.

### 5.13. Примеры: как выглядит граф

Ниже — один условный сервис **user-service** (Rust + Axum + PostgreSQL + Kafka). Это не реальный репозиторий, а иллюстрация того, что ctxspan построит после индексации в v0.2–v0.3.

#### Узлы графа (фрагмент)

| ID узла | Тип | Что это |
|---------|-----|---------|
| `route:POST /api/users` | HttpRoute | HTTP-эндпоинт регистрации |
| `route:GET /api/users/{id}` | HttpRoute | Получение профиля |
| `fn:server::routes::users::create_user` | Function | Обработчик POST |
| `fn:server::routes::users::get_user` | Function | Обработчик GET |
| `fn:server::db::save_user` | Function | Запись в БД |
| `fn:server::events::publish_user_created` | Function | Отправка события |
| `fn:server::workers::analytics_worker` | Function | Фоновый обработчик |
| `table:public.users` | SqlTable | Таблица пользователей |
| `column:public.users.user_id` | SqlColumn | Колонка идентификатора |
| `column:public.users.email` | SqlColumn | Колонка email |
| `topic:user.created` | KafkaTopic | Топик события «пользователь создан» |
| `env:JWT_SECRET` | EnvVar | Секрет для подписи токенов |
| `fn:server::auth::verify_token` | Function | Проверка JWT |

#### Рёбра графа (фрагмент)

| От | Связь | К | Откуда взялось |
|----|-------|---|----------------|
| `route:POST /api/users` | HANDLES | `fn:...::create_user` | axum-routes: `.route("/api/users", post(create_user))` |
| `fn:...::create_user` | CALLS | `fn:...::save_user` | rust-core: вызов функции |
| `fn:...::create_user` | CALLS | `fn:...::publish_user_created` | rust-core |
| `fn:...::save_user` | WRITES | `column:public.users.user_id` | sqlx-queries: `INSERT INTO users (user_id, ...)` |
| `fn:...::save_user` | WRITES | `column:public.users.email` | sqlx-queries |
| `fn:...::get_user` | READS | `column:public.users.user_id` | sqlx-queries: `SELECT user_id FROM users WHERE ...` |
| `fn:...::publish_user_created` | PUBLISHES | `topic:user.created` | kafka: `producer.send("user.created", ...)` |
| `fn:...::analytics_worker` | CONSUMES | `topic:user.created` | kafka: `consumer.subscribe(&["user.created"])` |
| `fn:...::analytics_worker` | READS | `column:public.users.user_id` | sqlx-queries |
| `fn:...::verify_token` | READS | `env:JWT_SECRET` | env-vars: `std::env::var("JWT_SECRET")` |
| `route:GET /api/users/{id}` | HANDLES | `fn:...::get_user` | axum-routes |
| `fn:...::get_user` | CALLS | `fn:...::verify_token` | rust-core |

#### Визуализация (упрощённо)

```mermaid
flowchart LR
  subgraph API
    R1["route:POST /api/users"]
    R2["route:GET /api/users/{id}"]
  end

  subgraph Code
    CU["create_user"]
    GU["get_user"]
    SU["save_user"]
    PU["publish_user_created"]
    AW["analytics_worker"]
    VT["verify_token"]
  end

  subgraph Data
    CID["column:users.user_id"]
    CEM["column:users.email"]
    TBL["table:public.users"]
  end

  subgraph Messaging
    TOP["topic:user.created"]
  end

  subgraph Config
    JWT["env:JWT_SECRET"]
  end

  R1 -->|HANDLES| CU
  R2 -->|HANDLES| GU
  CU -->|CALLS| SU
  CU -->|CALLS| PU
  GU -->|CALLS| VT
  SU -->|WRITES| CID
  SU -->|WRITES| CEM
  GU -->|READS| CID
  PU -->|PUBLISHES| TOP
  AW -->|CONSUMES| TOP
  AW -->|READS| CID
  VT -->|READS| JWT
  TBL --- CID
  TBL --- CEM
```

Граф хранится как набор пар «узел — связь — узел». Запросы (callers, blast_radius, env_usage) — это обход по рёбрам от заданной точки.

#### Откуда берутся связи: фрагменты кода

**HTTP → код** (извлекатель `axum-routes`, confidence ~0.95):

```rust
Router::new()
    .route("/api/users", post(create_user))
    .route("/api/users/{id}", get(get_user))
```

→ рёбра `HANDLES`: `route:POST /api/users` → `create_user`, и т.д.

**Код → БД** (извлекатели `sql-migrations` + `sqlx-queries`):

```sql
-- migrations/001_users.sql
CREATE TABLE users (user_id UUID PRIMARY KEY, email TEXT NOT NULL);
```

→ узлы `table:public.users`, `column:public.users.user_id`, `column:public.users.email`.

```rust
sqlx::query!("INSERT INTO users (user_id, email) VALUES ($1, $2)", id, email)
```

→ ребро `WRITES`: `save_user` → `column:public.users.user_id` (confidence ~0.85, парсинг SQL-строки).

**Код → Kafka** (извлекатель `kafka`, v0.3):

```rust
producer.send(FutureRecord::to("user.created").payload(&payload), ...);
consumer.subscribe(&["user.created"])?;
```

→ `PUBLISHES`: `publish_user_created` → `topic:user.created`;  
→ `CONSUMES`: `analytics_worker` → `topic:user.created`.

**Код → env** (извлекатель `env-vars`, v0.2):

```rust
let secret = std::env::var("JWT_SECRET")?;
```

→ `READS`: `verify_token` → `env:JWT_SECRET` (confidence ~0.95).

Без этих автоматически найденных рёбер blast radius невозможен: инструмент не «угадывает» последствия, а **идёт по уже построенному графу**.

Подробнее о том, **как именно** из разных частей репозитория складывается цепочка «маршрут → функция → таблица → Kafka» — в [5.14](#514-как-строится-системная-цепочка).

---

### 5.14. Как строится системная цепочка

Этот раздел отвечает на вопрос: *если я понимаю дерево импортов (файл A импортирует файл B), как из того же репозитория получается связь «метод → таблица → Kafka»?*

#### Два разных графа в одной базе

ctxspan хранит **один общий граф**, но рёбра в нём бывают разных типов и появляются из **разных извлекателей**. Это не одно дерево, а **набор связей между узлами разных доменов**.

| | Граф импортов / вызовов (v0.1) | Системный граф (v0.2+) |
|---|-------------------------------|------------------------|
| **Узлы** | file, mod, fn | + route, table, column, topic, env |
| **Рёбра** | IMPORTS, CALLS, REFERENCES | + HANDLES, READS, WRITES, PUBLISHES, CONSUMES |
| **Как строится** | tree-sitter + разрешение имён в Rust | + отдельные extractors по SQL, Axum, Kafka |
| **Вопрос** | «Кто вызывает эту функцию?» | «Куда уходит POST /users — до БД и очереди?» |

Дерево импортов — **однородное**: узлы одного класса (модули, функции), связи `IMPORTS` / `CALLS`.

Системная цепочка — **не дерево**, а **цепочка обхода** по разнородным рёбрам: HTTP-узел связан с функцией (`HANDLES`), функция — с колонкой (`WRITES`), другая функция — с топиком (`PUBLISHES`). Связь «таблица → Kafka» **напрямую** обычно **не строится** — между ними почти всегда есть код (или триггер в SQL, см. ниже).

#### Как выглядят данные: узел и ребро

В SQLite после `ctxspan index` каждый узел и каждое ребро — **отдельная строка**. Это не nested JSON-дерево, а **таблица связей** (как в graph database).

**Таблица `nodes`:**

```sql
CREATE TABLE nodes (
  id TEXT PRIMARY KEY,        -- например fn:server::db::save_user
  kind TEXT NOT NULL,         -- fn | route | column | topic | ...
  name TEXT,                  -- человекочитаемое имя: save_user
  path TEXT,                  -- файл в репо: server/src/db/users.rs
  span_start INTEGER,         -- байт/строка начала символа в файле
  span_end INTEGER,
  content_hash TEXT,          -- hash файла (для инкрементальной индексации)
  metadata JSON               -- доп. поля: schema, method, line, ...
);
```

**Таблица `edges`:**

```sql
CREATE TABLE edges (
  src TEXT NOT NULL,          -- id узла-источника
  dst TEXT NOT NULL,          -- id узла-назначения
  kind TEXT NOT NULL,         -- CALLS | WRITES | PUBLISHES | ...
  confidence REAL DEFAULT 1.0,
  source_extractor TEXT,      -- rust-core | sqlx-queries | kafka | ...
  metadata JSON,              -- provenance: file, line, matched_pattern
  PRIMARY KEY (src, dst, kind)
);
```

**Пример строк в `nodes` (фрагмент):**

| id | kind | name | path | metadata |
|----|------|------|------|----------|
| `route:POST /api/users` | route | POST /api/users | `server/src/routes/mod.rs` | `{"method":"POST","path":"/api/users"}` |
| `fn:server::routes::users::create_user` | fn | create_user | `server/src/routes/users.rs` | `{"line":24,"visibility":"pub"}` |
| `fn:server::db::save_user` | fn | save_user | `server/src/db/users.rs` | `{"line":12}` |
| `fn:server::events::publish_user_created` | fn | publish_user_created | `server/src/events/kafka.rs` | `{"line":18}` |
| `table:public.users` | table | users | `server/migrations/001_users.sql` | `{"schema":"public"}` |
| `column:public.users.user_id` | column | user_id | `server/migrations/001_users.sql` | `{"schema":"public","table":"users"}` |
| `topic:user.created` | topic | user.created | `server/src/events/kafka.rs` | `{"broker_hint":"KAFKA_BOOTSTRAP"}` |

**Пример строк в `edges` (фрагмент):**

| src | dst | kind | confidence | source_extractor | metadata |
|-----|-----|------|------------|------------------|----------|
| `route:POST /api/users` | `fn:server::routes::users::create_user` | HANDLES | 0.96 | axum-routes | `{"file":"server/src/routes/mod.rs","line":18}` |
| `fn:server::routes::users::create_user` | `fn:server::db::save_user` | CALLS | 0.94 | rust-core | `{"file":"server/src/routes/users.rs","line":31}` |
| `fn:server::routes::users::create_user` | `fn:server::events::publish_user_created` | CALLS | 0.93 | rust-core | `{"file":"server/src/routes/users.rs","line":32}` |
| `fn:server::db::save_user` | `column:public.users.user_id` | WRITES | 0.88 | sqlx-queries | `{"sql_fragment":"INSERT INTO users (user_id, ...)"}` |
| `fn:server::events::publish_user_created` | `topic:user.created` | PUBLISHES | 0.92 | kafka | `{"pattern":"FutureRecord::to(\"user.created\")"}` |
| `table:public.users` | `column:public.users.user_id` | CONTAINS | 1.0 | sql-migrations | `{"migration":"001_users.sql"}` |

**JSON-представление того же фрагмента** (как в golden graph или ответе MCP):

```json
{
  "nodes": [
    {
      "id": "route:POST /api/users",
      "kind": "route",
      "name": "POST /api/users",
      "path": "server/src/routes/mod.rs",
      "metadata": { "method": "POST", "path": "/api/users" }
    },
    {
      "id": "fn:server::routes::users::create_user",
      "kind": "fn",
      "name": "create_user",
      "path": "server/src/routes/users.rs",
      "metadata": { "line": 24 }
    },
    {
      "id": "column:public.users.user_id",
      "kind": "column",
      "name": "user_id",
      "path": "server/migrations/001_users.sql",
      "metadata": { "schema": "public", "table": "users" }
    },
    {
      "id": "topic:user.created",
      "kind": "topic",
      "name": "user.created",
      "path": "server/src/events/kafka.rs"
    }
  ],
  "edges": [
    {
      "src": "route:POST /api/users",
      "dst": "fn:server::routes::users::create_user",
      "kind": "HANDLES",
      "confidence": 0.96,
      "source_extractor": "axum-routes",
      "metadata": { "file": "server/src/routes/mod.rs", "line": 18 }
    },
    {
      "src": "fn:server::routes::users::create_user",
      "dst": "fn:server::db::save_user",
      "kind": "CALLS",
      "confidence": 0.94,
      "source_extractor": "rust-core"
    },
    {
      "src": "fn:server::db::save_user",
      "dst": "column:public.users.user_id",
      "kind": "WRITES",
      "confidence": 0.88,
      "source_extractor": "sqlx-queries",
      "metadata": { "sql_fragment": "INSERT INTO users (user_id, email)" }
    },
    {
      "src": "fn:server::routes::users::create_user",
      "dst": "fn:server::events::publish_user_created",
      "kind": "CALLS",
      "confidence": 0.93,
      "source_extractor": "rust-core"
    },
    {
      "src": "fn:server::events::publish_user_created",
      "dst": "topic:user.created",
      "kind": "PUBLISHES",
      "confidence": 0.92,
      "source_extractor": "kafka"
    }
  ]
}
```

Цепочка «POST /users → таблица → Kafka» **не хранится одной записью**. Она **собирается при запросе** обходом нескольких рёбер подряд.

#### Пошаговая индексация: что добавляется на каждом этапе

При `ctxspan index` extractors запускаются **последовательно**; каждый **добавляет** узлы и рёбра в общую SQLite, не перезаписывая предыдущие.

```
Шаг 1  rust-core          → fn, mod, file + IMPORTS, CALLS, REFERENCES
Шаг 2  axum-routes        → route + HANDLES (route → fn)
Шаг 3  sql-migrations     → table, column, migration + CONTAINS, DEFINES
Шаг 4  sqlx-queries       → READS, WRITES (fn → column)
Шаг 5  kafka               → topic + PUBLISHES, CONSUMES (fn → topic)
Шаг 6  env-vars            → env + READS (fn → env)
```

**Шаг 1 — rust-core** (v0.1). Обходит `.rs` файлы, tree-sitter строит AST. Появляются узлы функций и рёбра `CALLS` между ними. На этом этапе **нет** ни таблиц, ни Kafka — только код.

Исходник:

```rust
// server/src/routes/users.rs
pub async fn create_user(body: Json<CreateUser>) -> Result<...> {
    let user = save_user(&body).await?;
    publish_user_created(&user).await?;
    Ok(...)
}
```

После шага 1 в графе:

```
fn:create_user --CALLS--> fn:save_user
fn:create_user --CALLS--> fn:publish_user_created
```

**Шаг 2 — axum-routes**. Парсит регистрацию роутера, **сопоставляет** строку пути и имя handler-функции с уже существующим узлом `fn:create_user` (по имени символа).

```rust
.route("/api/users", post(create_user))
```

Добавляется:

```
route:POST /api/users --HANDLES--> fn:create_user
```

Связь HTTP → код: extractor знает соглашение Axum (`.route(path, method(handler))`), а rust-core уже создал узел `fn:create_user`.

**Шаг 3 — sql-migrations**. Парсит SQL-файлы миграций **независимо от Rust-кода**.

```sql
CREATE TABLE public.users (
  user_id UUID PRIMARY KEY,
  email   TEXT NOT NULL
);
```

Добавляются узлы:

```
table:public.users
column:public.users.user_id
column:public.users.email
```

И рёбра:

```
migration:001_users.sql --DEFINES--> table:public.users
table:public.users --CONTAINS--> column:public.users.user_id
```

На этом шаге **ещё нет** связи `save_user → column` — миграции описывают **схему**, а не то, какой код её использует.

**Шаг 4 — sqlx-queries**. Снова обходит Rust-код, ищет SQL-строки в телах функций.

```rust
// server/src/db/users.rs
pub async fn save_user(body: &CreateUser) -> Result<User> {
    sqlx::query!(
        "INSERT INTO users (user_id, email) VALUES ($1, $2)",
        id, &body.email
    ).execute(pool).await?;
    ...
}
```

Extractor парсит литерал `"INSERT INTO users (user_id, email) ..."`, сопоставляет `users.user_id` с узлом `column:public.users.user_id` из шага 3 и добавляет:

```
fn:save_user --WRITES--> column:public.users.user_id
fn:save_user --WRITES--> column:public.users.email
```

**Стыковка доменов:** sqlx-queries **не знает** про Axum; он только связывает **имя функции** с **именем колонки** из SQL. Цепочка route → fn → column складывается **через два ребра** (`HANDLES` + `CALLS` + `WRITES`), записанные разными extractors.

**Шаг 5 — kafka**. Аналогично: ищет в коде литералы топиков.

```rust
pub async fn publish_user_created(user: &User) -> Result<()> {
    producer.send(
        FutureRecord::to("user.created").payload(&payload),
        ...
    ).await?;
    Ok(())
}
```

Добавляется:

```
topic:user.created                                    (новый узел)
fn:publish_user_created --PUBLISHES--> topic:user.created
```

#### Как из рёбер получается цепочка route → handler → таблица → Kafka

Запрос `route_to_data("POST /api/users")` — **обход графа**, не магический вывод:

```
1. Старт: route:POST /api/users
2. HANDLES → fn:create_user
3. CALLS   → fn:save_user
4. WRITES  → column:public.users.user_id
5. (возврат к fn:create_user)
6. CALLS   → fn:publish_user_created
7. PUBLISHES → topic:user.created
```

Визуально — **разветвление от одного handler**, а не линейная линия «таблица порождает Kafka»:

```mermaid
flowchart TD
  R["route:POST /api/users"]
  CU["fn:create_user"]
  SU["fn:save_user"]
  PU["fn:publish_user_created"]
  COL["column:public.users.user_id"]
  TOP["topic:user.created"]

  R -->|HANDLES| CU
  CU -->|CALLS| SU
  CU -->|CALLS| PU
  SU -->|WRITES| COL
  PU -->|PUBLISHES| TOP
```

**Важно:** в типичном приложении событие в Kafka отправляет **код приложения** (`publish_user_created`), вызванный **из того же handler**, что и `save_user`. ctxspan видит две ветки от `create_user`, а не ребро `column → topic`.

#### А что если Kafka вызывается триггером в PostgreSQL?

Частый вопрос: *INSERT в таблицу → триггер → NOTIFY / внешний процесс → Kafka*. Это **другая архитектура**, и статический анализ здесь слабее.

**Что ctxspan может (v0.2+, при расширении sql-migrations):**

```sql
CREATE TRIGGER trg_user_created
  AFTER INSERT ON users
  FOR EACH ROW
  EXECUTE FUNCTION notify_user_created();
```

- узел `trigger:public.users.trg_user_created`
- ребро `trigger:... --FIRES_ON--> table:public.users`
- если тело функции `notify_user_created` в той же миграции содержит анализируемый паттерн (например, `pg_notify('user.created', ...)`), возможен узел `channel:user.created` или эвристическая связь с топиком

**Чего ctxspan не видит без runtime:**

| Механизм | Проблема |
|----------|----------|
| Триггер вызывает PL/pgSQL, который пишет в outbox-таблицу; отдельный процесс читает и шлёт в Kafka | Связь trigger → Kafka **вне репозитория приложения** или через динамический SQL |
| Debezium / logical replication | Инфраструктура, не код в repo |
| Топик в env, не в литерале | kafka-extractor не знает значение на этапе index |

**Политика проекта:** для MVP и v0.2 основной сценарий — **явные вызовы в коде** (Axum → fn → sqlx → kafka). Триггеры — опциональное расширение sql-migrations с пометкой низкого confidence. Если цепочка идёт через триггер, в ответе MCP будет разрыв: `WRITES → table`, но не `→ topic`, пока extractor не найдёт статически анализируемую связь.

#### Сравнение: дерево импортов vs системная цепочка

**Дерево импортов** (один extractor, один тип связи):

```
file:routes/users.rs
  └─ IMPORTS ──> mod:server::db
       └─ DEFINES ──> fn:save_user
            └─ CALLS ──> fn:query (внутри sqlx)
```

Вопрос: «какие модули связаны?» — обход только по `IMPORTS` / `CALLS` между `fn`.

**Системная цепочка** (несколько extractors, разные kind):

```
route:POST /api/users
  └─ HANDLES ──> fn:create_user          [axum-routes]
       ├─ CALLS ──> fn:save_user        [rust-core]
       │    └─ WRITES ──> column:...    [sqlx-queries]
       └─ CALLS ──> fn:publish_...       [rust-core]
            └─ PUBLISHES ──> topic:...   [kafka]
```

Вопрос: «куда уходит HTTP-запрос?» — обход по **разным** kind рёбер; узлы промежуточных типов (`route`, `column`, `topic`) созданы **разными** проходами индексации.

#### Итог: из чего складывается ответ агенту

| Этап | Что происходит |
|------|----------------|
| **Index** | Каждый extractor добавляет узлы и рёбра в SQLite; стыковка по id (`fn:create_user`, `column:public.users.user_id`) |
| **Serve** | Граф загружается в petgraph в памяти |
| **Query** | MCP tool обходит рёбра нужных типов от стартового узла |
| **Response** | Список узлов + рёбра + confidence + path к файлам |

Агент не получает «объяснение бизнес-логики». Он получает **структурированный подграф** — набор id, kind, path, line — и сам (или через Cursor) открывает код в указанных местах.

---

### 5.15. Blast radius: как формируется ответ

**Blast radius** («радиус поражения») — MCP-инструмент (v0.2+), который отвечает: *какие части системы могут быть затронуты, если изменить или удалить указанный узел*.

Запрос: `blast_radius("column:public.users.user_id")`  
Аналоги: `env_usage("JWT_SECRET")` для env; `neighbors("topic:user.created", ...)` или `blast_radius("topic:user.created")` для Kafka.

#### Алгоритм (упрощённо)

1. **Найти стартовый узел** по ID (`column:public.users.user_id`, `env:JWT_SECRET`, `topic:user.created`).
2. **Обойти граф в обратном направлении** — от «точки изменения» к «потребителям»:
   - для колонки: кто **READS** / **WRITES** эту колонку;
   - дальше: кто **CALLS** эти функции;
   - дальше: какие **HttpRoute** **HANDLES** эти handlers;
   - для топика: кто **PUBLISHES** / **CONSUMES**;
   - для env: кто **READS** переменную, и дальше callers / routes.
3. **Собрать подграф** — все достигнутые узлы и рёбра между ними.
4. **Отфильтровать и ограничить** — по умолчанию не более 50 узлов, сортировка по «близости» к стартовому узлу.
5. **Вернуть JSON** с `confidence`, `provenance` на каждом ребре и флагом `partial: true`, если результат обрезан.

Инструмент **не симулирует runtime** и **не гарантирует полноту**. Он показывает статически обнаруженные связи. Формулировка ответа: «возможно затронуто N узлов», не «безопасно» и не «исчерпывающий список».

#### Пример 1: колонка `users.user_id`

**Вопрос:** что может сломаться, если удалить или изменить тип колонки `user_id`?

**Обход графа (обратно от колонки):**

```
column:public.users.user_id
  ↑ WRITES  save_user          ← create_user ← POST /api/users
  ↑ READS   get_user           ← GET /api/users/{id}
  ↑ READS   analytics_worker   ← CONSUMES ← topic:user.created
                                 ↑ PUBLISHES ← publish_user_created ← create_user
```

**Ответ MCP (сокращённо):**

```json
{
  "origin": "column:public.users.user_id",
  "summary": "possibly_affected: 9 nodes",
  "partial": false,
  "nodes": [
    {
      "id": "column:public.users.user_id",
      "kind": "column",
      "name": "public.users.user_id"
    },
    {
      "id": "fn:server::db::save_user",
      "kind": "fn",
      "path": "server/src/db/users.rs",
      "line": 12,
      "relation": "WRITES",
      "confidence": 0.88
    },
    {
      "id": "fn:server::routes::users::create_user",
      "kind": "fn",
      "path": "server/src/routes/users.rs",
      "line": 24,
      "relation": "CALLS",
      "confidence": 0.94
    },
    {
      "id": "route:POST /api/users",
      "kind": "route",
      "relation": "HANDLES",
      "confidence": 0.96,
      "provenance": { "extractor": "axum-routes", "file": "server/src/routes/mod.rs", "line": 18 }
    },
    {
      "id": "fn:server::routes::users::get_user",
      "kind": "fn",
      "path": "server/src/routes/users.rs",
      "line": 41,
      "relation": "READS via fn",
      "confidence": 0.86
    },
    {
      "id": "route:GET /api/users/{id}",
      "kind": "route",
      "relation": "HANDLES",
      "confidence": 0.96
    },
    {
      "id": "fn:server::workers::analytics_worker",
      "kind": "fn",
      "path": "server/src/workers/analytics.rs",
      "line": 8,
      "relation": "READS",
      "confidence": 0.82
    },
    {
      "id": "topic:user.created",
      "kind": "topic",
      "relation": "CONSUMES (transitive)",
      "confidence": 0.90
    }
  ],
  "advisory": "Static analysis only. Dynamic SQL, ORM magic, and runtime-only paths may be missing."
}
```

**Что понимает разработчик из ответа:** затронуты регистрация (POST), профиль (GET), фоновая аналитика через Kafka. Перед миграцией стоит проверить эти три зоны — без ручного поиска по репозиторию.

#### Пример 2: переменная окружения `JWT_SECRET`

**Вопрос:** что может сломаться, если сменить или удалить `JWT_SECRET`?

**Обход:**

```
env:JWT_SECRET
  ↑ READS  verify_token
  ↑ CALLS  get_user, middleware::auth_guard, ...
  ↑ HANDLES  GET /api/users/{id}, GET /api/admin/..., ...
```

Для env часто используется отдельный tool `env_usage("JWT_SECRET")` — тот же принцип, но стартовый узел `env:JWT_SECRET`, обход только по `READS` и дальше по `CALLS` / `HANDLES`.

**Ответ MCP (сокращённо):**

```json
{
  "origin": "env:JWT_SECRET",
  "summary": "possibly_affected: 6 nodes",
  "readers": [
    {
      "id": "fn:server::auth::verify_token",
      "path": "server/src/auth/jwt.rs",
      "line": 15,
      "confidence": 0.95,
      "provenance": { "extractor": "env-vars", "pattern": "std::env::var(\"JWT_SECRET\")" }
    }
  ],
  "transitive": [
    { "id": "fn:server::routes::users::get_user", "relation": "CALLS verify_token" },
    { "id": "route:GET /api/users/{id}", "relation": "HANDLES get_user" },
    { "id": "fn:server::middleware::require_admin", "relation": "CALLS verify_token" },
    { "id": "route:GET /api/admin/stats", "relation": "HANDLES require_admin" }
  ],
  "documented_in": [".env.example"],
  "advisory": "Env read via config struct or indirect lookup may be missing."
}
```

**За счёт чего ответ:** извлекатель `env-vars` находит явные обращения к переменной в коде; rust-core связывает callers; axum-routes поднимает цепочку до HTTP-эндпоинтов. Смена секрета без координации затронет все маршруты, которые проходят через `verify_token`.

#### Пример 3: Kafka-топик `user.created`

**Вопрос:** что может сломаться, если переименовать, удалить или изменить схему сообщений в топике `user.created`?

**Обход:**

```
topic:user.created
  ↑ PUBLISHES  publish_user_created  ← create_user  ← POST /api/users
  ↑ CONSUMES   analytics_worker
  ↑ READS      analytics_worker → column:users.user_id  (косвенно: worker читает БД)
```

**Ответ MCP (сокращённо):**

```json
{
  "origin": "topic:user.created",
  "summary": "possibly_affected: 7 nodes",
  "producers": [
    {
      "id": "fn:server::events::publish_user_created",
      "path": "server/src/events/kafka.rs",
      "line": 22,
      "confidence": 0.92,
      "provenance": { "extractor": "kafka", "pattern": "FutureRecord::to(\"user.created\")" }
    }
  ],
  "consumers": [
    {
      "id": "fn:server::workers::analytics_worker",
      "path": "server/src/workers/analytics.rs",
      "line": 5,
      "confidence": 0.90
    }
  ],
  "upstream_routes": [
    { "id": "route:POST /api/users", "chain": "create_user → publish_user_created" }
  ],
  "downstream_data": [
    { "id": "column:public.users.user_id", "via": "analytics_worker READS" }
  ],
  "advisory": "Topic name from runtime variable without string literal will not appear."
}
```

**За счёт чего ответ:** извлекатель `kafka` находит строковые литералы топика в producer/consumer; rust-core и axum-routes поднимают цепочку до API; sqlx-queries показывает, что consumer ещё и читает колонку в БД. Переименование топика затронет и регистрацию пользователя, и analytics worker.

#### Сводка: три типа изменений — один механизм

| Изменяете | Стартовый узел | Ключевые рёбра обхода | Что увидите в ответе |
|-----------|----------------|----------------------|----------------------|
| Колонку БД | `column:schema.table.col` | READS, WRITES → CALLS → HANDLES → PUBLISHES/CONSUMES | API, функции, очереди, другие таблицы |
| Env-переменную | `env:NAME` | READS → CALLS → HANDLES | Функции и эндпоинты, зависящие от конфига |
| Kafka-топик | `topic:name` | PUBLISHES, CONSUMES → CALLS → HANDLES, READS | Producer, consumer, связанные API и данные |

Во всех случаях ответ строится **не из рассуждений модели**, а из **заранее проиндексированного графа**. Агент получает структурированный список узлов с путями к файлам и может точечно открыть код для проверки.

#### Что ответ не покажет (важно для ожиданий)

| Ситуация | Почему нет в графе |
|----------|-------------------|
| SQL собран через `format!()` | sqlx-queries не видит строку на этапе индексации |
| Топик задан через env без литерала в коде | kafka-extractor не знает значение runtime |
| Внешний серvice читает топик, но его нет в репо | индексируется один репозиторий |
| Бизнес-логика «ломается только для VIP» | статический анализ не знает правила домена |

Такие пропуски отражаются в низком `confidence` или отсутствии узла; поле `advisory` в ответе напоминает, что нужна ручная проверка.

---


## 6. Преимущества

### 6.1. Для разработчика

- **Экономия времени** — вместо ручного grep и открытия десятков файлов агент получает структурированный ответ за один вызов.
- **Экономия контекста** — десятки узлов JSON вместо тысяч строк кода; контекст агента может сжаться в несколько раз.
- **Системный взгляд** — видны связи между кодом, API, БД, очередями, а не только «кто кого вызывает».
- **Простая установка** — один бинарник, локальная SQLite, без облачных сервисов и отдельных баз данных.
- **Прозрачность** — каждая связь имеет confidence и provenance; агент и человек могут проверить источник.

### 6.2. Для бизнеса и команды

- **Снижение риска при изменениях** — blast radius показывает, что может пострадать от миграции БД или смены конфигурации, до того как изменение попадёт в production.
- **Ускорение onboarding** — новый разработчик (или его AI-ассистент) быстрее понимает, как связаны части системы.
- **Актуальность** — граф строится автоматически из кода, не устаревает как ручная документация.
- **Open source** — нет vendor lock-in, можно использовать на своей инфраструктуре.

### 6.3. Отличия от конкурентов

| Конкурент | Их фокус | Отличие ctxspan |
|-----------|----------|-----------------|
| GraphLens | Multi-lang code graph | ctxspan добавляет system graph (API, БД, очереди) |
| ctxgraph | Rust, SQLite, KG для агентов | ctxspan — статический анализ кода + система, не LLM-extraction |
| codegraph | Callers, impact, 32 языка | ctxspan — cross-domain blast radius, не гонка за количеством языков |
| Sourcegraph / Cody | Enterprise, SCIP, embeddings | ctxspan — OSS, system graph, один бинарник |
| skim | Сжатие файлов/AST | ctxspan — граф запросов (callers, route→DB), не сжатие текста |
| graft | Read policy / outlines | ctxspan — явный граф + system extractors |

**Позиционирование одной фразой:** ctxspan — MCP-слой короткого контекста: граф связей кода **и** системы, не замена Cursor.

---

## 7. Ограничения и риски

### 7.1. Что граф не видит

| Ситуация | Пример |
|----------|--------|
| Reflection / eval / dynamic import | Вызов функции по строковому имени |
| Макросы | `macro_rules!`, derive-макросы |
| Бизнес-правила | «Если VIP — другая ветка логики» |
| Семантика без явной связи в коде | «Где JWT» без naming convention |
| Динамически собранные маршруты | Роуты, определённые в runtime |
| SQL, собранный через format! | Строка запроса не является литералом |

**Политика:** 80–90% точности достаточно; пропуски помечаются `confidence` и `partial`; агент дочитывает файл по `span`.

### 7.2. Граф не заменяет RAG

| Подход | Силён в | Слаб в |
|--------|---------|--------|
| grep | Точный текст | Нет структуры, шум |
| RAG (vectors) | «Где JWT авторизация?» | Цепочки зависимостей |
| Граф (ctxspan) | callers, impact, route→DB | Нет «смысла» без имени/связи |

**Лучшая схема (v0.3+):** семантический поиск (embeddings) → граф (расширение соседей) → агент открывает 5–8 файлов, не 50.

### 7.3. Технические риски

| Риск | Митигация |
|------|-----------|
| Извлекатели ломаются от новых версий фреймворков | Плагины, версионирование rules |
| Агент доверяет неверному графу | confidence, partial, advisory-only |
| Раздувание scope | Жёсткие фазы v0.1 / v0.2 / v0.3 |
| Макросы / dynamic dispatch | Низкий confidence, документированные ограничения |

---

## 8. Дорожная карта

> **Целевой продуктовый стек:** React, Express, NestJS, GraphQL, PostgreSQL, MongoDB.  
> **v0.4** ✅: Sequelize, kafkajs, MCP multi-root, incoming `route_to_data`.  
> **v0.4.1** ✅: unique `KafkaTopics.x`, `@InjectModel`.  
> **v0.5** ✅: Prisma, TypeORM, Next.js, RabbitMQ, ClickHouse, Fastify; OpenAPI spike без crate ([V0.5.md](V0.5.md)).  
> **v0.8** закрыта 2026-08-31: live крупные стеки ([V0.8.md](V0.8.md)). **v0.7** закрыта 2026-08-31: готово к продакшену. Не embeddings / HTTP MCP.  
> **v0.6** ✅: P0 свежесть serve / coverage / замер / route path; P1 ClickHouse / Mongo / Apollo codegen ([V0.6.md](V0.6.md)).

### Языки, фреймворки и данные по версиям

| Версия | Язык (L0–L1) | Фреймворки (L2) | Данные / системный граф (L3) |
|--------|--------------|-----------------|------------------------------|
| **v0.1** | Rust | — | — |
| **v0.2** | JavaScript / TypeScript | — | **PostgreSQL**, **MongoDB**, env-vars, blast_radius |
| **v0.3** | TS/JS (доработки) | **React**, **Express**, **NestJS**, **GraphQL** | UI → API; REST + GraphQL → код → PG/Mongo |
| **v0.3.1** | тот же стек | долг эвристик (mount, env, method CALLS, …) | ✅ закрыта |
| **v0.3.2** | тот же стек | хвосты живых репо (Nest path, orval CALLS) | ✅ закрыта |
| **v0.4** | TS/JS | Sequelize, kafkajs | MCP multi-root; `route_to_data` incoming; `topic:` | ✅ закрыта |
| **v0.4.1** | тот же стек | unique `KafkaTopics.x`; `@InjectModel` | ✅ закрыта |
| **v0.5** | плагины | Next.js ✅ #4, Fastify ✅ #7 | Prisma ✅ #2; TypeORM ✅ #3; RabbitMQ ✅ #5; ClickHouse ✅ #6; OpenAPI ✅ #8 без crate | ✅ закрыта |
| **v0.6** | serve reload, coverage | Apollo codegen (#8) | CH/Mongo live-or-fixture (#6–#7) | ✅ закрыта |

#### Целевой стек — что даёт каждый extractor

| Технология | Extractor | Версия | Что в графе |
|------------|-----------|--------|-------------|
| **PostgreSQL** | `sql-migrations`, `pg-queries` | v0.2 | `table`, `column`; `fn --READS/WRITES--> column` из SQL-строк и migrations |
| **MongoDB** | `mongodb-queries` | v0.2 | `collection`; `fn --READS/WRITES--> collection` из driver/mongoose |
| **React** | `react-components` | v0.3 | `component`, hooks; `RENDERS`, `USES_HOOK` |
| **Express** | `express-routes` | v0.3 | `route:GET /path` `--HANDLES-->` handler |
| **NestJS** | `nestjs-routes` | v0.3 | `@Controller` + `@Get/@Post` → `route` → handler |
| **GraphQL** | `graphql` | v0.3 | `gql:Query.users`, `gql_type:User`; `RESOLVES` → fn; связь с PG/Mongo |
| **Sequelize** | `sequelize` | v0.4 | `table:` из `@Table` / `tableName`; READS/WRITES с seed fn |
| **Prisma** | `prisma` | v0.5 | `schema.prisma` → `table:` / `column:`; `prisma.user.findMany` READS/WRITES |
| **TypeORM** | `typeorm` | v0.5 | `@Entity` → `table:` / `column:`; `getRepository` / `InjectRepository` READS/WRITES |
| **Next.js** | `nextjs` | v0.5 | App/Pages file → `route:` + HANDLES |
| **RabbitMQ** | `rabbitmq` | v0.5 | `exchange`/`queue`/`binding`; PUBLISHES/CONSUMES/BINDS |
| **ClickHouse** | `clickhouse` | v0.5 | `ch_table`/`ch_column`/`ch_mv`; client insert/query READS/WRITES |
| **Fastify** | `fastify` | v0.5 | `fastify.get/post` + `register` prefix → `route:` + HANDLES |
| **Kafka (kafkajs)** | `kafkajs` | v0.4 | `topic:` литерал; PUBLISHES / CONSUMES |

Примеры связей:

```
Express:
  app.post('/api/users', createUser)
  → route:POST /api/users --HANDLES--> fn:src/routes/users.ts#createUser

NestJS:
  @Controller('users') @Post() create()
  → route:POST /api/users --HANDLES--> fn:users.controller.ts#create

GraphQL:
  @Query(() => [User]) users() { ... }
  → gql:Query.users --RESOLVES--> fn:users.resolver.ts#users

React:
  <RegisterForm /> → <UserCard />
  → component:...#RegisterForm --RENDERS--> component:...#UserCard

PostgreSQL:
  pool.query('INSERT INTO users (user_id) ...')
  → fn:saveUser --WRITES--> column:public.users.user_id

MongoDB:
  db.collection('users').insertOne(...)
  → fn:saveUser --WRITES--> collection:users
```

#### v0.5 — не в чеклисте v0.4 / v0.4.1

| Технология | Почему не в Lola-фазах |
|------------|------------------|
| **Prisma / TypeORM** | Prisma ✅ #2; TypeORM ✅ #3 |
| **Next.js** | Next.js ✅ #4 |
| **RabbitMQ** | RabbitMQ ✅ #5 |
| **ClickHouse** | ClickHouse ✅ #6 |
| **Fastify** | Fastify ✅ #7 |
| **OpenAPI-only** | spike ✅ #8 без crate (ADR-027) |
| **Embeddings, Terraform** | RAG и инфра — V0.5 #9 |

---

### v0.1 — Rust, граф кода

**Цель:** рабочий граф Rust-кода + CLI + MCP для Cursor. **Статус:** закрыта ([V0.1.md](V0.1.md)).

**Что входит:**
- Команды: index, find, callers, callees, references, stats, serve, check
- Индексация: файлы, модули, функции, struct, enum, trait, impl, use/import
- MCP tools: find, callers, callees, references, neighbors
- Хранение: SQLite в `.ctxspan/graph.db`
- Тестирование: эталонный граф (golden graph) + проверка на [mini-redis](https://github.com/tokio-rs/mini-redis)

**Что не входит:** TypeScript, React, Axum, SQL, env, Kafka, blast_radius, embeddings.

**Критерии готовности:**
- `cargo install` собирает бинарник
- `ctxspan index` на тестовом репозитории < 1 минуты
- MCP query < 100 ms
- callers верны на ≥ 5 эталонных примерах
- README с инструкцией установки и подключения к Cursor

**Оценка сроков:** 4–6 недель full-time.

### v0.2 — TypeScript + PostgreSQL + MongoDB

**Цель:** языковой граф TS/JS и **data layer** целевого стека; blast_radius по колонкам и коллекциям.

**Что добавляется:**
- **typescript-core** — импорты, функции, классы, CALLS
- **sql-migrations** — таблицы и колонки PostgreSQL из migration-файлов
- **pg-queries** — `pool.query('SELECT ...')`, SQL-строки в Node/Rust коде → READS/WRITES
- **mongodb-queries** — `collection('users')`, mongoose model → READS/WRITES на коллекции
- **env-vars**
- **axum-routes** — HANDLES; MCP: blast_radius, env_usage, route_to_data (Axum)
- Инкрементальная индексация

**Что не входит в v0.2:** React, Express, NestJS, GraphQL.

**Статус:** закрыта как фаза — [V0.2.md](V0.2.md). Express HANDLES — v0.3.

**Killer question v0.2:** «Что сломается, если удалить колонку `users.user_id` или поле в коллекции `users`?»

**Оценка сроков:** +4–6 недель после v0.1.

### v0.3 — React + Express + NestJS + GraphQL

**Цель:** full-stack на целевом стеке; цепочки REST/GraphQL → код → PostgreSQL/MongoDB → React.  
**Статус:** закрыта как фаза — [V0.3.md](V0.3.md).

**Что добавляется:**
- **react-components** — компоненты, hooks, JSX-дерево
- **express-routes** — REST → handler
- **nestjs-routes** — декораторы → handler
- **graphql** — `.graphql` schema, `@Query`/`@Mutation`, Apollo/NestJS GraphQL → RESOLVES → fn
- **http-client** — fetch/axios → CALLS на seed `route` / `gql`
- Full-stack fixture + golden graph
- MCP: `route_to_data` для REST (Express/NestJS) и GraphQL

**Оценка сроков:** +6–10 недель после v0.2 (четыре framework extractors + http-client).

### v0.4 — Sequelize, kafkajs, MCP multi-root

**Цель:** агент видит Kafka topics и Sequelize tables на Lola; в Cursor — граф открытого репо (не только graph-ai); `route_to_data` показывает UI CALLS.  
**Статус:** закрыта как фаза — [V0.4.md](V0.4.md).

**Что добавляется:**
- **sequelize** — model → `table:` + READS/WRITES
- **kafkajs** — литерал topic → `topic:` + PUBLISHES / CONSUMES
- MCP: несколько graph.db / выбор по workspace root
- `route_to_data`: входящие CALLS (component/hook → route)

**Что не входит:** Prisma, TypeORM, Next.js, RabbitMQ, ClickHouse, embeddings.

**Killer:** `blast_radius` / `neighbors` от `topic:…`; `route-to-data GET /api/broadcasts/active` включает `PublicModelProfilePage`.

### v0.4.1 — хвосты Lola

**Статус:** закрыта — [V0.4.1.md](V0.4.1.md). Unique `KafkaTopics.x`; `@InjectModel(Class)` без суффикса `Model`.

### v0.5 — Prisma, Next.js и прочий стек вне Lola

**Статус:** закрыта — [V0.5.md](V0.5.md) #1–#9 (2026-08-30). Embeddings / HTTP MCP / rename — только по отдельной просьбе.

- **ORM:** Prisma ✅, TypeORM ✅
- **Frontend meta:** Next.js ✅
- **Очереди:** RabbitMQ ✅
- **Другие БД:** ClickHouse ✅
- **Другие HTTP:** Fastify ✅ (Axum HANDLES уже v0.2)
- **Прочее:** OpenAPI-only ✅ spike без crate; embeddings закрыт без кода

### Метрики успеха

| Метрика | Цель |
|---------|------|
| Индексация 100k строк Rust | < 30 сек (холодный старт) |
| Запрос MCP p95 | < 100 ms |
| Precision callers | ≥ 80% на тестовом наборе |
| Demo blast_radius | ≥ 70% верных узлов на vertical slice |

---

## 9. Конкурентное окружение

Рынок «граф кода + MCP + экономия токенов» переполнен. ctxspan занимает нишу **code + system graph** — связи не только внутри кода, но и между кодом, API, БД, очередями и конфигурацией.

```
                    только код          code + system
                         │                    │
  grep / read files      │                    │
                         │    GraphLens       │
                         │    codegraph       │    ctxspan (цель)
                         │    ctxgraph        │
                         │                    │
  RAG / embeddings  ─────┴────────────────────┴── hybrid (v0.3)
```

Подробная таблица конкурентов — в [LANDSCAPE.md](LANDSCAPE.md).

---

## 10. Текущий статус

| Аспект | Статус |
|--------|--------|
| Документация | Живой статус — [STATUS.md](STATUS.md). Фазы v0.1–v0.8 закрыты |
| Архитектурные решения (ADR) | [KNOWLEDGE_BASE.md](KNOWLEDGE_BASE.md) |
| Исходный код | CLI, MCP и extractors v0.1–v0.8 в workspace |
| v0.7 | Закрыта, контракт продакшена |
| v0.8 | Закрыта, live крупные стеки |
| Дальше | Сверка с идеей — [GAPS.md](GAPS.md). Новый язык и Terraform отдельно |

**Дальше:** не Express. Фазы до v0.8 закрыты. Открытые хвосты — в [GAPS.md](GAPS.md).

---

## 11. Связанные документы

| Документ | Содержание |
|----------|------------|
| [KNOWLEDGE_BASE.md](KNOWLEDGE_BASE.md) | Архитектура, roadmap, ADR |
| [BACKGROUND.md](BACKGROUND.md) | Предыстория, граф vs RAG |
| [V0.1.md](V0.1.md) | Scope v0.1 (закрыта) |
| [V0.2.md](V0.2.md) | Scope v0.2 (закрыта как фаза) |
| [V0.3.md](V0.3.md) | Scope v0.3, критерии готовности |
| [USER_STORIES.md](USER_STORIES.md) | User stories по версиям |
| [SCENARIOS.md](SCENARIOS.md) | Конкретные сценарии: запрос → ответ |
| [EXTRACTORS.md](EXTRACTORS.md) | План извлекателей |
| [LANDSCAPE.md](LANDSCAPE.md) | Конкуренты и позиционирование |
| [GLOSSARY.md](GLOSSARY.md) | Словарь терминов |
| [CONFIG.md](CONFIG.md) | Формат конфигурации |
| [NAMING.md](NAMING.md) | Выбор имени ctxspan |

---

*Живой статус — [STATUS.md](STATUS.md). Обзор поправлен 2026-12-03: граф лежит в `.ctxspan/graph.db`, фазы v0.1–v0.8 закрыты.*
