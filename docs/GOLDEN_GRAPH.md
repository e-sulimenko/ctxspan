# Эталонный граф (golden graph) — graph-ai

Как хранить «ожидаемый результат» индексации для тестов и CI.

**Решение (N-4):** JSON в git + SQLite только как рабочее хранилище (не как эталон).

---

## Суть решения

| Что | Формат | Где |
|-----|--------|-----|
| Рабочий граф после `index` | SQLite (`.graph-ai/graph.db`) | Локально, в `.gitignore` |
| Эталон для тестов | **JSON** | В git, рядом с тестами или demo |
| Полный dump SQLite | Не используем | Не коммитим в репозиторий |

**Почему не чистый JSON всего графа:** на большом репо эталон раздуется до десятков тысяч узлов — не для git и не для review.

**Почему не SQLite dump:** в diff PR не видно, что изменилось; править руками неудобно.

**Компромисс:** в git лежит JSON с **ожидаемым подмножеством** узлов и рёбер — только то, что важно для конкретного сценария или версии.

---

## Принцип: эталон по сценарию, не снимок всего репо

Один JSON-файл = один проверяемый сценарий (или одна версия extractors).

Примеры имён (когда появится demo):

```
golden/
  v0.1-rust.json                # rust-mini CALLS/IMPORTS (v0.1)
  v0.2-sql-migrations.json      # data-slice sql-migrations subset (#3)
  v0.2-pg-mongo.json            # data-slice pg-queries + mongodb-queries (#5)
  v0.2-env.json                 # data-slice env-vars (#6)
  v0.2-axum.json                # data-slice axum-routes HANDLES (#7)
  v0.2-blast-radius.json        # полный vertical slice (#10)
  v0.3-express.json             # fullstack-slice express-routes HANDLES
  v0.3-nestjs.json              # nestjs-routes
  v0.3-graphql.json             # gql + RESOLVES
  v0.3-react.json               # component + RENDERS
  v0.3-http.json                # component CALLS route
  v0.3-fullstack.json           # UI → API → handler → data (полный slice)
  v0.4-orm-kafka.json           # sequelize table + kafkajs topic (+ InjectModel / KafkaTopics v0.4.1)
  v0.5-prisma.json              # Prisma schema table/column + client READS/WRITES
  v0.5-typeorm.json             # TypeORM @Entity table/column + repo READS/WRITES
  v0.5-nextjs.json              # Next.js App/Pages route + HANDLES
  v0.5-rabbitmq.json            # amqplib exchange/queue/binding + PUBLISHES/CONSUMES
  v0.5-clickhouse.json          # ClickHouse ch_table/ch_mv + client READS/WRITES
  v0.5-fastify.json             # Fastify get/post/register prefix + HANDLES
  v0.6-precision-calls.json / v0.6-precision-handles.json  # замер precision CALLS (rust-mini) и HANDLES (fullstack-slice)
  v0.6-mongo.json               # native db.collection + mongoose model/Schema, users + orders
  v0.6-apollo.json              # unique *Document (codegen) → gql:Query.users + UsersPage CALLS
```

CI: `graph-ai index . && graph-ai check golden/v0.1-rust.json`  
Команда `check` сравнивает SQLite после индексации с JSON-эталоном.

**Автотесты:** E2E в `crates/ctxspan/tests/` (`golden*.rs`, `regression.rs`) — `init` → `index fixture` → `check golden`. Изоляция через `tests/common/mod.rs` (temp `.ctxspan`, не workspace). При новом сценарии — JSON здесь **и** тест. См. [DEV.md § Тестирование](DEV.md#тестирование).

---

## Формат JSON (черновик)

```json
{
  "version": 1,
  "description": "Ожидаемые узлы и рёбра после индексации demo-server",
  "nodes": [
    {
      "id": "fn:server::routes::users::create_user",
      "kind": "fn",
      "name": "create_user",
      "path": "server/src/routes/users.rs"
    },
    {
      "id": "column:public.users.user_id",
      "kind": "column",
      "name": "user_id"
    }
  ],
  "edges": [
    {
      "src": "fn:server::routes::users::checkout",
      "dst": "fn:server::routes::users::create_user",
      "kind": "CALLS",
      "min_confidence": 0.8
    },
    {
      "src": "fn:server::routes::users::create_user",
      "dst": "column:public.users.user_id",
      "kind": "WRITES",
      "min_confidence": 0.6
    }
  ],
  "options": {
    "allow_extra_nodes": true,
    "allow_extra_edges": true
  }
}
```

### Поля

| Поле | Обязательно | Смысл |
|------|-------------|-------|
| `version` | да | Версия схемы JSON (пока `1`) |
| `description` | нет | Человекочитаемый комментарий |
| `nodes` | нет* | Узлы, которые **должны** быть в графе |
| `edges` | да | Рёбра, которые **должны** быть |
| `min_confidence` | нет | Минимальная уверенность ребра (default 0.0) |

\* Для v0.1 достаточно только `edges`, если id узлов однозначно следуют из рёбер. Явный список `nodes` удобен для blast_radius-сценариев.

### `options`

| Опция | Default | Смысл |
|-------|---------|-------|
| `allow_extra_nodes` | `true` | В SQLite могут быть лишние узлы — не ошибка |
| `allow_extra_edges` | `true` | Лишние рёбра — не ошибка (extractors улучшаются) |
| `strict_nodes` | `false` | Если `true` — лишние узлы из списка `nodes` = fail |

**Логика CI:** эталон задаёт **минимум** («это обязательно должно быть»), а не побайтовое равенство всего графа. Так проще эволюция extractors без постоянного переписывания эталона.

---

## Как работает `graph-ai check`

```
1. index репозитория → SQLite
2. загрузить golden/*.json
3. для каждого ребра в JSON:
     есть ли (src, dst, kind) в SQLite?
     confidence >= min_confidence?
4. для каждого узла в JSON (если strict):
     есть ли id в SQLite?
5. exit 0 / 1 + человекочитаемый diff в stdout
```

Пример вывода при ошибке:

```
FAIL golden/v0.1-rust-callers.json
  missing edge: fn:server::checkout -[CALLS]-> fn:server::create_user
  low confidence: fn:server::retry -[CALLS]-> fn:server::create_user (0.55 < 0.8)
```

---

## Идентификаторы

Формат `id`, `src`, `dst` — по [NODE_IDS.md](NODE_IDS.md): `kind:qualifier`.

---

## Когда обновлять эталон

| Ситуация | Действие |
|----------|----------|
| Исправили баг extractor — граф стал **правильнее** | Обновить JSON в том же PR |
| Добавили новый сценарий | Новый файл в `golden/` |
| Рефакторинг demo (переименовали fn) | Обновить id в JSON |

Команда `graph-ai golden update golden/foo.json` (позже) — выгрузить текущие рёбра из SQLite в JSON для ручной правки. Не автоматический коммит без review.

---

## Связь с demo

Demo-репозиторий пока **не проектируем** (N-5).  
Когда появится — в его корне или в graph-ai в `fixtures/` / `demo/` лежат JSON-эталоны.

Kafka и RabbitMQ — **отдельные** golden-файлы (N-1).

---

## Что не делаем

- Не храним `.graph-ai/graph.db` в git
- Не использу SQL dump как эталон
- Не требуем полного совпадения всего графа репозитория

---

## ADR

**ADR-013 (N-4):** эталон — JSON scenario-subset в git; SQLite — только runtime; `check` проверяет «ожидаемые рёбра есть», с опцией strict.

См. [OPEN_QUESTIONS.md](OPEN_QUESTIONS.md) — N-4 закрыт.
