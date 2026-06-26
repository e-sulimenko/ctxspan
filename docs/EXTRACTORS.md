# Извлекатели (extractors) — graph-ai

План модулей, которые достают узлы и рёбра из кода и конфигов.  
Для каждого: источники данных, типичная уверенность, ограничения.

Общий trait (черновик):

```rust
trait Extractor {
    fn name(&self) -> &str;
    fn extract(&self, ctx: &ExtractContext) -> ExtractResult; // nodes + edges
}
```

---

## Языки

### rust-core (v0.1, P0)

**Что извлекает:** File, Module, Function, Struct, Enum, Trait, Impl, Const, Use/import.

**Источник:** tree-sitter (grammar rust), обход AST.

**Рёбра:** DEFINES, IMPORTS, CALLS (best effort), REFERENCES (text match + scope).

**Уверенность:**
- DEFINES, IMPORTS (явные `use`) — 0.95+
- CALLS (прямой вызов `foo()`) — 0.85–0.95
- CALLS через trait / макрос — 0.3–0.6 или пропуск

**Ограничения:** `macro_rules!`, `include!`, trait objects, `dyn`, async trait.

---

### typescript-core (v0.2, P1)

**Что:** Module, Function, Class, Interface, Type, Import/Export.

**Источник:** tree-sitter typescript / javascript.

**Рёбра:** IMPORTS, CALLS, EXTENDS, IMPLEMENTS.

**Уверенность:** ниже Rust из‑за dynamic import, `require()`, barrel exports.

**Позже:** tsc для разрешения path aliases (`@/components`).

---

## Фреймворки — backend

### axum-routes (v0.2, P1)

**Узлы:** HttpRoute `{ method, path }`

**Рёбра:** HANDLES (route → handler function)

**Источники:**
- `.route("/users", post(create_user))`
- Router macro patterns (если найдём стабильный AST-паттерн)

**Уверенность:** 0.9+ для явных `.route()` / `.get()` / `.post()`

**Не видит:** роуты, собранные динамически в runtime.

---

## Фреймворки — frontend

### react-components (v0.3, P2)

**Узлы:** ReactComponent, Hook usage

**Рёбра:**
- DEFINES (export function/class component)
- IMPORTS
- RENDERS (parent JSX → child component)
- USES_HOOK (`useEffect`, custom hooks)

**Источники:** tree-sitter TSX/JSX.

**Уверенность:**
- явный `<UserCard />` — 0.85+
- `{condition && <UserCard />}` — 0.7
- `component={UserCard}` — 0.5

**Не видит:** HOC, render props без явного JSX-тега, CSS modules-only usage.

---

## Данные

### sql-migrations (v0.2, P1)

**Узлы:** SqlTable, SqlColumn, Migration (file)

**Источники:** `migrations/*.sql`, `CREATE TABLE`, `ALTER TABLE`.

**Рёбра:** DEFINES (migration → table), CONTAINS (table → column)

**Уверенность:** 0.95+ для статического SQL в migration-файлах.

---

### sqlx-queries (v0.2, P1)

**Узлы:** связь Function → SqlTable/Column

**Рёбра:** READS, WRITES

**Источники:**
- `sqlx::query!("SELECT ... FROM users")`
- `sqlx::query_as` со строковым литералом
- `.bind()` без ORM magic

**Уверенность:** 0.7–0.9 (парсинг SQL строк — эвристика)

**Не видит:** SQL собранный через format!, query builder без литерала.

---

### clickhouse-schema (v0.3, P2)

**Узлы:** ClickHouseTable, MaterializedView

**Источники:** `.sql` migrations CH, `CREATE MATERIALIZED VIEW`, конфиги.

**Рёбра:** READS (MV → source table), WRITES

---

## Очереди сообщений

### kafka (v0.3, P2)

**Узлы:** KafkaTopic

**Рёбра:** PUBLISHES, CONSUMES

**Источники:**
- строковые литералы в `producer.send("topic", ...)`
- rdkafka / kafka crate config
- env `KAFKA_TOPIC_*`
- docker-compose / K8s env

**Уверенность:** 0.8+ для литерала; 0.6 для переменной из env

**Ограничения:** топик из переменной runtime без статического значения.

---

### rabbitmq (v0.3, P2)

**Узлы:** RabbitMQExchange, RabbitMQQueue, RabbitMQBinding

**Рёбра:**
- PUBLISHES (fn → exchange)
- DECLARES (fn → queue/exchange)
- BINDS (exchange → queue + routing_key)
- CONSUMES (fn → queue)

**Источники:**
- lapin: `channel.queue_declare`, `basic_publish`, `basic_consume`
- amqprs и аналоги
- `definitions.json` (RabbitMQ export)
- Spring `@RabbitListener` (если позже Java — не v0.3)

**Пример связей:**
```
notify_user() --PUBLISHES--> Exchange:events
Exchange:events --BINDS[rk=email]> Queue:email.send
email_worker() --CONSUMES--> Queue:email.send
```

**Уверенность:** ниже Kafka — больше indirection через exchange и bindings.

**Зачем отдельно от Kafka:** другая модель; один абстрактный «Queue» не подходит.

---

## Конфигурация

### env-vars (v0.2, P1)

**Узлы:** EnvVar

**Рёбра:** READS (code → env), DOCUMENTS (`.env.example` → env)

**Источники:**
- `std::env::var("X")`, `dotenvy`
- `process.env.X` (TS)
- `.env`, `.env.example`, docker-compose `environment:`

**Уверенность:** 0.9+ для прямого var name в коде.

---

### openapi (v0.3, P2)

**Узлы:** OpenAPISpec, HttpRoute (декларативные)

**Рёбра:** EXPOSES, сопоставление с axum-routes (если path совпадает)

**Зачем:** связь документации API с кодом; fallback если роуты не извлеклись из кода.

---

## Инфраструктура (позже)

### docker-compose (v0.3+, P3)

**Узлы:** DockerService

**Рёбра:** DEPLOYS, CONFIGURES (env сервиса)

**Scope v0.3:** только имена сервисов и env, без полного compose-графа.

---

## Приоритет реализации

| Порядок | Extractor | Версия |
|---------|-----------|--------|
| 1 | rust-core | v0.1 |
| 2 | sql-migrations | v0.2 |
| 3 | axum-routes | v0.2 |
| 4 | sqlx-queries | v0.2 |
| 5 | env-vars | v0.2 |
| 6 | typescript-core | v0.2 |
| 7 | react-components | v0.3 |
| 8 | kafka | v0.3 |
| 9 | rabbitmq | v0.3 |
| 10 | clickhouse-schema | v0.3 |
| 11 | openapi | v0.3 |

---

## Открытые вопросы по extractors

| ID | Вопрос | Комментарий |
|----|--------|-------------|
| E-1 | Один extractor на crate или группировка? | Lean: `graph-ai-extract-axum` отдельно |
| E-2 | Версионирование rules (`rule_version`) | Да — для CI и regression |
| E-3 | RabbitMQ и Kafka в demo | **Отдельные demo**, не один репо | N-1 |
| E-4 | Приоритет lapin vs amqprs для Rust demo | Зависит от demo repo |
