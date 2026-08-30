# Конфиг и данные — `.ctxspan/`

> **Продукт:** ctxspan. Как `.cursor/` — отдельная служебная папка в корне репозитория.

```
my-repo/
  .ctxspan/
    ctxspan.yaml    # конфиг
    graph.db        # граф после index (SQLite)
  src/
```

Инициализация:

```bash
ctxspan init          # создать .ctxspan/ctxspan.yaml; дописать .ctxspan/ в .gitignore
ctxspan init --force  # перезаписать конфиг
ctxspan index
```

Путь к конфигу по умолчанию: **`.ctxspan/ctxspan.yaml`**.  
Переопределение: `ctxspan --config /path/to/ctxspan.yaml index`.  
Несколько графов (отдельные `graph.db`, без склейки id): `ctxspan --config a.yaml --config b.yaml find Foo`. `index` / `init` / `check` принимают только один `--config`.

---

## Минимальная схема (v0.1)

```yaml
version: 1
root: ..
ignore:
  - target/
  - "**/node_modules/"
  - .ctxspan/
languages:
  - rust
```

`root: ..` — корень репозитория **относительно** `.ctxspan/` (родительская директория).

---

## Значения по умолчанию

| Поле | Default | Комментарий |
|------|---------|-------------|
| `version` | `1` | Обязательно |
| `root` | `..` | Repo root относительно `.ctxspan/` |
| `ignore` | см. init | Плюс `.gitignore` при index. Не игнорьте `**/graphql/**` / `modules/**`, если нужен клиентский `gql` / `useQuery` |
| `languages` | `[rust]` | v0.1 — только rust |

**Граф:** всегда `.ctxspan/graph.db` (рядом с конфигом). Отдельного поля `output` нет.

---

## Пример: mini-redis

```bash
git clone https://github.com/tokio-rs/mini-redis
cd mini-redis
ctxspan init
ctxspan index
ctxspan stats
```

`ctxspan init` дописывает `.ctxspan/` в `.gitignore` репозитория, если этого паттерна ещё нет (`.ctxspan` без слэша тоже считается уже заданным). Существующий ignore не затирается; если файла нет — создаётся с одной строкой.

---

## MCP в Cursor

Подключение (путь к бинарнику и конфигу — **абсолютные**; `cwd` в Cursor может игнорироваться):

```json
{
  "mcpServers": {
    "ctxspan": {
      "command": "/path/to/ctxspan",
      "args": [
        "serve",
        "--config",
        "/path/to/repo/.ctxspan/ctxspan.yaml"
      ]
    }
  }
}
```

Несколько репозиториев — повторить `--config` (каждый SQLite свой; id **не** префиксируются именем репо):

```json
{
  "mcpServers": {
    "ctxspan": {
      "command": "/path/to/ctxspan",
      "args": [
        "serve",
        "--config",
        "/abs/graph-ai/.ctxspan/ctxspan.yaml",
        "--config",
        "/abs/lola-core/.ctxspan/ctxspan.yaml"
      ]
    }
  }
}
```

`find` / `callers` / `route_to_data` ищут по всем графам. Одно имя в нескольких репо → `partial` + `candidates` с полем `root` (абсолютный путь репо). Опциональный параметр MCP `root` — подстрока или точный путь — сужает граф. Один `--config`: JSON как раньше (нет `root` / `graphs`).

Перед `serve`: `ctxspan init` и `ctxspan index` в **каждом** репо.

**После `ctxspan index` рестарт MCP не нужен.** Долгоживущий `serve` перед запросом сравнивает `MAX(file_hashes.indexed_at)` с тем, что было при последней сборке petgraph, и перечитывает граф. `blast_radius` / `route_to_data` / `neighbors` видят новые узлы без Restart.

**После `cargo build` ctxspan — рестарт процесса MCP** (Restart / toggle сервера или полный выход, **Cmd+Q**), если `mcp.json` указывает на этот бинарник (часто `target/debug/ctxspan`). Процесс держит **старый** бинарь; пересборка на диске сама `serve` не подхватывает. Новый extractor в коде не появится, пока процесс не перезапущен.

`stats.indexed_at` / `index_age_seconds` — свежесть **индекса** (когда писали `graph.db`). `stats.serve_started_at` — первое открытие этого процесса; `stats.memory_loaded_at` — последняя пересборка petgraph. Это не версия бинарника.

**Reload в Settings часто недостаточно** для **нового бинарника**. Cursor кэширует список tools (`snapshotEpoch`) на всё время жизни приложения. Если в UI всё ещё 6 tools, а `ctxspan blast-radius --help` уже есть — полностью выйти из Cursor (**Cmd+Q**, не закрытие окна) и открыть снова. Проверка, что бинарник живой: новый чат + в карточке MCP должен быть `blast_radius`.

### Tools (10)

| Tool | Когда использовать |
|------|-------------------|
| `find` | Поиск символа по имени или id |
| `callers` | Кто вызывает функцию (рефакторинг, breaking change) |
| `callees` | Кого вызывает функцию (понять логику fn) |
| `references` | Все инцидентные рёбра кроме DEFINES |
| `neighbors` | BFS вокруг символа — связанный код |
| `blast_radius` | Что может задеть изменение column/collection/env (incoming, advisory) |
| `env_usage` | Какой код читает env-переменную (имена, не значения) |
| `route_to_data` | HTTP route или GraphQL operation → handler → READS/WRITES (Axum v0.2; Express/NestJS/gql — v0.3) |
| `coverage` | Дыры графа: route без HANDLES, table/ch_table/collection без READS\|WRITES, gql без RESOLVES. Предпочитать пустому blast_radius — «дыры нет» ≠ «tool сломался» |
| `stats` | Размер графа; `indexed_at` / `index_age_seconds` — свежесть **индекса**; `serve_started_at` / `memory_loaded_at` — процесс и petgraph. Несколько `--config`: суммы сверху + массив `graphs` |

Ответы — JSON (как CLI), лимит 50. На рёбрах (`blast_radius`, `route_to_data`, `neighbors`, `references`): `confidence` и `provenance.extractor` (имя extractor). `blast_radius` также отдаёт `advisory` и `partial: true` при обрезке. Не дублирует grep по тексту — только граф вызовов/импортов.

### Подсказки агенту

- **Server instructions** — в `ctxspan-mcp` (`#[tool_handler]`).
- **Cursor rule** — `.cursor/rules/project.mdc` § MCP.
- Post-v0.1 (prompts, resources, …): [OPEN_QUESTIONS.md § N-9](OPEN_QUESTIONS.md#n-9-mcp-agent-ux-post-v01).

---

## Поля v0.2+

```yaml
index:
  incremental: true   # default; skip unchanged files on re-index

# extractors: [typescript, sql-migrations, pg-queries, mongodb-queries, env-vars, axum-routes, express-routes, nestjs-routes, graphql, react-components, sequelize, kafkajs, prisma, typeorm, nextjs, rabbitmq, clickhouse, fastify]
# v0.5: prisma … fastify; MCP: несколько --config
# mcp: { result_limit: 50 }
```

`index --force` на CLI игнорирует hash-кэш и пересобирает граф полностью.

Повторный `index`: hash-changed + dependents (CALLS/IMPORTS, транзитивно, [#15](V0.3.1.md)). Сигнатура/тип без rename — не invalidation ([ADR-017](KNOWLEDGE_BASE.md#adr-017-semantic-invalidation-отложена-v031-18)).

---

## Связанные документы

- [V0.1.md](V0.1.md)
- [V0.2.md](V0.2.md)
- [V0.3.md](V0.3.md)
- [DEV.md](DEV.md)
