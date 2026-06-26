# Сценарии использования — graph-ai

Конкретные ситуации: что спрашивает человек или агент, что делает graph-ai, что получается на выходе.

Фаза указана по roadmap: **v0.1** (только Rust-код), **v0.2** (системный срез), **v0.3** (React, очереди).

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

## 6. «Куда уходит POST /users?» (v0.2)

**Запрос:** `route_to_data("POST /users")`

**Цепочка:** HttpRoute → handler fn → WRITES → SqlTable → (optional) PUBLISHES → KafkaTopic / RabbitMQExchange

---

## 7. Kafka: кто пишет в топик user.created? (v0.3)

**Узлы:** `KafkaTopic:user.created`

**Рёбра:** PUBLISHES ← функции с `producer.send("user.created", ...)` или конфиг

**Запрос:** `neighbors("KafkaTopic:user.created", edge_kinds=["PUBLISHES", "CONSUMES"])`

---

## 8. RabbitMQ: кто слушает очередь email.send? (v0.3)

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

**Цепочка (идеал):**
```
ReactComponent:RegisterForm
  --CALLS--> fetch POST /api/register
  --HANDLES--> HttpRoute POST /register (backend)
  --CALLS--> register_user()
  --WRITES--> users
  --PUBLISHES--> user.registered (Kafka или RabbitMQ)
```

**Реальность v0.3:** часть рёбер с confidence 0.5–0.7; агент дочитывает файлы по span.

---

## 11. CI: граф не сломался после изменения extractor (v0.3)

**Команда:** `graph-ai index --check demo/`

**Сравнение:** текущий граф vs golden graph (эталон).

**При расхождении:** CI падает, maintainer смотрит diff рёбер.

---

## 12. Monorepo: зависимость между crate и frontend (v0.3+)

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
| 6 | route_to_data | ❌ | ✅ | ✅ |
| 7 | Kafka | ❌ | ❌ | ✅ |
| 8 | RabbitMQ | ❌ | ❌ | ✅ |
| 9 | React components | ❌ | ❌ | ✅ |
| 10 | Full-stack цепочка | ❌ | частично | ✅ |
| 11 | CI golden graph | ✅ базово | ✅ | ✅ |
| 12 | Monorepo boundaries | ❌ | частично | ✅ |

---

## Demo repo (отложено)

Проектирование demo-репозитория — **после v0.1** или перед v0.2.

Зафиксировано заранее:
- Kafka и RabbitMQ — **два отдельных** mini-demo (разная модель узлов).
- React — только в demo для **v0.3**.
- Идентификаторы узлов — см. [NODE_IDS.md](NODE_IDS.md).
