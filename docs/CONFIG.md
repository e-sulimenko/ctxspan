# Конфиг и данные — `.ctxspan/`

> **Продукт:** ctxspan. Настройки — дома; граф — в каждом репозитории.

```
~/.ctxspan/
  ctxspan.yaml      # один yaml: version, ignore, index.incremental
my-repo/
  .ctxspan/
    graph.db        # граф после index (SQLite); yaml в репо init не пишет
  src/
```

Инициализация:

```bash
ctxspan init          # ~/.ctxspan/ctxspan.yaml если нет; <repo>/.ctxspan/; .gitignore
ctxspan init --force  # перезаписать домашний yaml
ctxspan index         # walk-up до .ctxspan/; graph.db в этом репо
```

`CTXSPAN_HOME` перекрывает каталог домашнего `.ctxspan` (тесты).

`--config` — только CLI / тесты / fixtures (layout yaml рядом с `graph.db`). В mcp.json флага нет. Несколько графов: `ctxspan --config a.yaml --config b.yaml find Foo`. `index` / `init` / `check` принимают только один `--config`.

Нет `graph.db` → `serve` ошибка (`ctxspan init` / `index`), не пустой сервер.

---

## Домашний yaml (v0.7)

```yaml
version: 1
ignore:
  - target/
  - "**/node_modules/"
  - .ctxspan/
index:
  incremental: true
```

Поля **`languages` нет** (удалено: indexer его не читал). Отсев деревьев — `ignore` + `.gitignore` репо. Поля **`root` в домашнем файле нет**: корень = репозиторий, в котором лежит `.ctxspan/graph.db`.

Старый `<repo>/.ctxspan/ctxspan.yaml` (fixtures, `--config`) может содержать `root: ..` — корень относительно каталога yaml.

---

## Значения по умолчанию

| Поле | Default | Комментарий |
|------|---------|-------------|
| `version` | `1` | Обязательно |
| `ignore` | см. init | Плюс `.gitignore` при index. Не игнорьте `**/graphql/**` / `modules/**`, если нужен клиентский `gql` / `useQuery` |
| `index.incremental` | `true` | `index --force` игнорирует hash-кэш |

**Граф:** всегда `<repo>/.ctxspan/graph.db`. Не класть db рядом с домашним yaml: id узлов без префикса репо. Отдельного поля `output` нет.

Fixture `--config`: `graph.db` рядом с yaml внутри `.ctxspan/`.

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

Подключение: **без `--config`**. Если Cursor подставляет чужой cwd — `"cwd": "${workspaceFolder}"`.

```json
{
  "mcpServers": {
    "ctxspan": {
      "command": "/absolute/path/to/ctxspan",
      "args": ["serve"],
      "cwd": "${workspaceFolder}"
    }
  }
}
```

`serve` без `--config`: walk-up от cwd до `.ctxspan/graph.db`; настройки из `~/.ctxspan/ctxspan.yaml`. Несколько репозиториев в одном процессе — по-прежнему `--config` на CLI/fixtures (каждый SQLite свой; id **не** префиксируются именем репо). В продакшен-mcp.json этого нет: один workspace = один graph.db.

`find` / `callers` / `route_to_data` ищут по всем загруженным графам. Одно имя в нескольких репо → `partial` + `candidates` с полем `root`. Опциональный параметр MCP `root` — подстрока или точный путь — сужает граф.

Перед `serve`: `ctxspan init` и `ctxspan index` в **этом** репо.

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
# v0.5: prisma … fastify; MCP: serve без --config (walk-up); --config для fixtures
# mcp: { result_limit: 50 }
```

`index --force` на CLI игнорирует hash-кэш и пересобирает граф полностью.

Повторный `index`: hash-changed + dependents (CALLS/IMPORTS, транзитивно, [#15](V0.3.1.md)). Сигнатура/тип без rename — не invalidation ([ADR-017](KNOWLEDGE_BASE.md#adr-017-semantic-invalidation-отложена-v031-18)).

---

## Связанные документы

- [V0.7.md](V0.7.md)
- [V0.1.md](V0.1.md)
- [V0.2.md](V0.2.md)
- [V0.3.md](V0.3.md)
- [DEV.md](DEV.md)
