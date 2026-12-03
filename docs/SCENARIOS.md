# Сценарии использования — graph-ai

Конкретные ситуации: что спрашивает человек или агент, что делает graph-ai, что получается на выходе.

Фаза указана по roadmap: **v0.1** (только Rust-код), **v0.2** (системный срез), **v0.3** (Express, NestJS, GraphQL, React), **v0.4** (Sequelize, kafkajs, MCP multi-root), **v0.4+** (RabbitMQ, Prisma, …).

---

## 1. «Кто вызывает эту функцию?» (v0.1)

**Кontекст:** рефакторинг `process_order`, нужно понять blast radius на уровне кода.

**Запрос агента (MCP):** `callers("process_order")`

**Ответ graph-ai:**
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

**Дальше агент:** открывает 2 файла вместо grep по всему репо.

---

## 2. «Можно ли удалить этот struct?» (v0.1)

**Запрос:** `references("LegacyConfig")`

**Ответ:** список всех ссылок + `references` count.

**Если пусто (с confidence ≥ 0.8):** агент предлагает удалить, но с оговоркой «проверь макросы и reflection вручную».

---

## 3. «Покажи контекст вокруг символа» (v0.1)

**Запрос:** `neighbors("create_user", depth=2, edge_kinds=["CALLS", "IMPORTS"])`

**Ответ:** подграф ~15–30 узлов — цепочка вызовов и импорты.

**Зачем:** один вызов вместо десяти `callers`/`callees`/`read file`.

---

## 4. «Что сломается, если удалить колонку user_id?» (v0.2) ⭐

**Кontекст:** миграция БД, нужен полный след.

**Запрос:** `blast_radius("users.user_id")`

**Ожидаемый граф:**
```
users.user_id (SqlColumn)
  ← WRITES ← save_user() ← HANDLES ← POST /users
  ← READS  ← get_user_profile() ← HANDLES ← GET /users/{id}
  ← READS  ← analytics_worker() ← CONSUMES ← queue: user.events
```

**Ответ:** упорядоченный список узлов с `kind`, `confidence`, `provenance`.

**Важно:** текст «возможно затронуто 7 узлов», не «безопасно» / «полный список».

---

## 5. «Какой код читает JWT_SECRET?» (v0.2)

**Запрос:** `env_usage("JWT_SECRET")`

**Извлекатели:**
- `std::env::var("JWT_SECRET")` в Rust
- `process.env.JWT_SECRET` в TS (v0.2)
- упоминание в `.env.example` (узел EnvVar, связь CONFIGURES)

---

## 6. «Куда уходит POST /users?» (v0.2+)

**Запрос:** `route_to_data("POST /users")`

**Цепочка:** HttpRoute → handler fn → WRITES → column/collection

**v0.2:** Axum. **v0.3:** тот же tool для Express и NestJS; для GraphQL origin `gql:Query.name` / `gql:Mutation.name` (RESOLVES → fn → READS/WRITES).

---

## 7. Kafka: кто пишет в топик user.created? (v0.4)

**Узлы:** `topic:user.created`

**Рёбра:** PUBLISHES ← функции с `producer.send({ topic: "user.created", ... })` (kafkajs литерал)

**Запрос:** `neighbors("topic:user.created", edge_kinds=["PUBLISHES", "CONSUMES"])`

Чеклист: [V0.4.md](V0.4.md) #6.

---

## 8. RabbitMQ: кто слушает очередь email.send? (v0.4+)

**Отличие от Kafka:** нужны exchange, queue, binding.

**Пример графа:**
```
publish_email() --PUBLISHES--> Exchange:notifications
Exchange:notifications --BINDS--> Queue:email.send
Queue:email.send --CONSUMES--> send_email_handler()
```

**Запрос:** `neighbors("Queue:email.send", depth=3)`

**Извлекатели:** lapin/amqp-client строки, объявление queue в коде, rabbitmq definitions JSON, docker-compose env `RABBITMQ_*`.

---

## 9. React: где используется компонент UserCard? (v0.3)

**Запрос:** `references("UserCard")` + `neighbors(..., edge_kinds=["RENDERS"])`

**Узлы:** ReactComponent, импорты, JSX `<UserCard />` в родителях.

**Сложность:** re-export, lazy `React.lazy`, dynamic component — низкий confidence.

---

## 10. Full-stack: от кнопки до БД (v0.3)

**Вопрос:** «Что происходит при Submit на форме регистрации?»

**Цепочка (идеал v0.3):**
```
component:web/src/RegisterForm.tsx#RegisterForm
  --CALLS--> route:POST /api/register     # fetch/axios литерал
  --HANDLES--> fn:…#registerUser
  --WRITES--> column:public.users.user_id
```

**Реальность:** агент открывает файл по `path` и `line` из ответа. Очереди `PUBLISHES` / `CONSUMES` есть с v0.4.

---

## 11. CI: граф не сломался после изменения extractor (v0.1+)

**Команда:** `ctxspan check fixtures/golden/v0.3-fullstack.json` (после `index`)

**Сравнение:** текущий граф vs golden JSON.

**При расхождении:** CI падает, maintainer смотрит diff рёбер.

---

## 12. Monorepo: зависимость между crate и frontend (v0.4+)

**Кontekst:** Rust workspace + `packages/web`.

**Запрос:** `boundaries("crate:api-server")` — что импортирует / кто импортирует crate.

**Позже:** связь OpenAPI crate api-server ↔ generated client в web.

---

## Матрица: сценарий × версия

| # | Сценарий | v0.1 | v0.2 | v0.3 |
|---|----------|------|------|------|
| 1 | callers | ✅ | ✅ | ✅ |
| 2 | references / удаление | ✅ | ✅ | ✅ |
| 3 | neighbors | ✅ | ✅ | ✅ |
| 4 | blast_radius колонки | ❌ | ✅ | ✅ |
| 5 | env_usage | ❌ | ✅ | ✅ |
| 6 | route_to_data (Axum / Express / NestJS / gql) | ❌ | Axum | ✅ |
| 7 | Kafka | ❌ | ❌ | v0.4 |
| 8 | RabbitMQ | ❌ | ❌ | ❌ (v0.4+) |
| 9 | React components | ❌ | ❌ | ✅ |
| 10 | Full-stack цепочка (UI → API → DB) | ❌ | частично | ✅ |
| 11 | CI golden graph | ✅ базово | ✅ | ✅ |
| 12 | Monorepo boundaries | ❌ | частично | `boundaries` есть; OpenAPI-клиент нет |

Матрица выше обрывается на v0.3. Фазы v0.4–v0.8 закрыты: Sequelize, Kafka, Prisma, Next.js, TypeORM, RabbitMQ, ClickHouse, Fastify, Redux, Apollo. Живой список — [STATUS.md](STATUS.md).

---

## Demo repo (отложено)

Проектирование demo-репозитория — **после v0.1** или перед v0.2.

Зафиксировано заранее:
- Kafka — mini-demo / golden в **v0.4** ([V0.4.md](V0.4.md) #7); RabbitMQ — отдельный mini-demo в **v0.4+**.
- React / Express / NestJS / GraphQL — demo и golden в **v0.3** (`fixtures/fullstack-slice/`).
- Идентификаторы узлов — см. [NODE_IDS.md](NODE_IDS.md).
