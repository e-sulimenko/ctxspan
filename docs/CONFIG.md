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

## Установка

Пользователю не нужен Rust и не нужно копировать плагин руками. Нужен готовый файл под его систему: macOS и Ubuntu — `ctxspan`, Windows — `ctxspan.exe`. Файл macOS на Ubuntu не запустится, и наоборот.

Из каталога со скачанным файлом:

```bash
./ctxspan setup
```

`setup` делает три вещи:

1. Копирует бинарник в `~/.local/bin` (macOS, Ubuntu) или `%USERPROFILE%\bin` (Windows) и добавляет этот каталог в `PATH`, если его там ещё нет.
2. Пишет плагин `~/.config/opencode/plugins/ctxspan.ts`. Внутри лежит абсолютный путь к бинарнику. Плагин до модели вызывает `ctxspan span`.
3. Дописывает сервер `mcp.servers.ctxspan` (`type: local`, `command: [бинарник, serve]`, `protocol: legacy`, `codemode: false`). Остальные серверы и комментарии в файле остаются.

Дальше: новый терминал, перезапуск OpenCode, в каждом репозитории `ctxspan index`. `index` сам создаёт `.ctxspan/`, если его ещё нет. Повторный `index` — после изменений кода.

Проверка: `ctxspan --version`.

Каталог плагина и конфига — `$XDG_CONFIG_HOME/opencode`, когда эта переменная задана, иначе `~/.config/opencode`. Если там есть `opencode.jsonc`, сервер пишется в него: OpenCode накладывает этот файл поверх `opencode.json`. Если `opencode.jsonc` нет, сервер пишется в `opencode.json`, и файл создаётся. Повторный `setup` заменяет сервер `ctxspan` и заново пишет плагин.

Если `span` не нашёл бинарник, не открыл граф или завершился с ошибкой, плагин дописывает одну строку в system и печатает её в stderr OpenCode. Пустой stdout при коде 0 по-прежнему ничего не добавляет: в сообщении не было якоря.

Собрать файл самому: `cargo install --path crates/ctxspan`, затем `ctxspan setup`. `~/.cargo/bin` уже в `PATH`, `setup` всё равно кладёт копию в пользовательский bin и подключает OpenCode.

### Если setup не обновил PATH

Терминал ищет команду `ctxspan` в `PATH`. Плагин после `setup` использует абсолютный путь и от `PATH` не зависит.

Проверка после нового терминала: `ctxspan --version`.

### macOS

Обычная оболочка — zsh. Каталог `~/.local/bin` в системный `PATH` сам не входит.

```bash
mkdir -p "$HOME/.local/bin"
cp /path/to/ctxspan "$HOME/.local/bin/ctxspan"
chmod +x "$HOME/.local/bin/ctxspan"
echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$HOME/.zshrc"
source "$HOME/.zshrc"
```

Если файл скачан из браузера и система его блокирует:

```bash
xattr -d com.apple.quarantine "$HOME/.local/bin/ctxspan"
```

### Ubuntu

Файл должен быть сборкой под Linux.

```bash
mkdir -p "$HOME/.local/bin"
cp /path/to/ctxspan "$HOME/.local/bin/ctxspan"
chmod +x "$HOME/.local/bin/ctxspan"
echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$HOME/.bashrc"
source "$HOME/.bashrc"
```

`~/.profile` на Ubuntu добавляет `~/.local/bin`, только если каталог уже был на момент входа в сессию. Строка в `~/.bashrc` покрывает новый терминал.

### Windows

PowerShell. Пользовательский `PATH`, не системный. Нужен новый терминал: уже открытое окно старый `PATH` не увидит.

```powershell
New-Item -ItemType Directory -Force "$env:USERPROFILE\bin"
Copy-Item .\ctxspan.exe "$env:USERPROFILE\bin\ctxspan.exe"
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($userPath -notlike "*$env:USERPROFILE\bin*") {
  [Environment]::SetEnvironmentVariable("Path", "$env:USERPROFILE\bin;$userPath", "User")
}
```

Проверка: `where.exe ctxspan`, затем `ctxspan --version`.

Собрать файл самому, если готового нет: `cargo install --path crates/ctxspan` (кладёт бинарник в `~/.cargo/bin`, этот каталог уже в `PATH`) или `cargo build --release -p ctxspan` и дальше скопировать `target/release/ctxspan` как выше.

Все пять файлов сразу: `./scripts/build-binaries.sh` на macOS. В `dist/` кладёт Apple Silicon и Intel (macOS 11 и новее), Ubuntu x86_64 и arm64 (22.04 и новее, glibc 2.35) и Windows 10/11 x64. Нужен `cargo install --locked cargo-zigbuild`. Zig 0.14–0.16 берётся из PATH, иначе скрипт скачивает 0.15.2 в `dist/zig`. Какой файл для какой системы — `dist/README.txt`.

---

Инициализация:

```bash
ctxspan setup         # PATH + плагин OpenCode + MCP; граф репозитория не нужен
ctxspan upgrade       # последний GitHub Release для этой ОС вместо текущего бинарника
ctxspan init          # ~/.ctxspan/ctxspan.yaml если нет; <repo>/.ctxspan/; .gitignore
ctxspan init --force  # перезаписать домашний yaml
ctxspan index         # создаёт .ctxspan/, если его нет; graph.db в этом репо
ctxspan watch         # тот же index при изменении файлов; Ctrl-C останавливает
```

`ctxspan visualize` слушает `127.0.0.1` (порт выбирает ОС), печатает URL и открывает страницу уже построенного `.ctxspan/graph.db`. Масштаб холста — кнопки −/+, процент между ними; 100% — размер узла как нарисован. Граф модулей — круг на каждый компонент, соседние узлы на расстоянии 280. В окно он не вписывается: целиком его видно уменьшением масштаба. В WSL браузер Windows открывается через `wslview` или `cmd.exe /C start`, не через `xdg-open`. Если браузер не открылся, страница всё равно слушает напечатанный URL. Без базы команда пишет ту же ошибку, что `check`, и порт не занимает. `--no-open` не открывает браузер. Останов — Ctrl-C, отдельного демона нет. Это не MCP: агент по-прежнему ходит в `ctxspan serve` по stdio. Несколько `--config` команда не принимает.

`ctxspan upgrade` читает последний релиз `e-sulimenko/ctxspan` и подменяет запущенный файл. Имена файлов те же, что у скачивания: `ctxspan-macos-aarch64`, `ctxspan-macos-x86_64`, `ctxspan-linux-x86_64` (запасной `ctxspan-ubuntu-x86_64`), `ctxspan-linux-aarch64` (запасной `ctxspan-ubuntu-aarch64`), `ctxspan-windows-x86_64.exe`. Нужен `curl`. Пока релиза нет, команда пишет, что публичного релиза нет, и текущий файл не трогает. Ответ `407` — это прокси, а не пустой список релизов: команда повторяет запрос напрямую и в WSL ещё через `curl.exe`.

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

### Tools (12)

| Tool | Когда использовать |
|------|-------------------|
| `find` | Поиск символа по имени или id |
| `shared` | Один `topic` / `route` / `env` id в нескольких графах. `matched`, когда id есть больше чем в одном. Базы не сливает |
| `boundaries` | Кто импортирует `pkg` / `crate` / `mod` и что импортирует он. Только `IMPORTS` через границу |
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

## OpenCode

`ctxspan setup` ставит плагин в `~/.config/opencode/plugins/ctxspan.ts` и MCP-сервер `ctxspan` в `~/.config/opencode/opencode.json`. Плагин — не MCP-клиент: он запускает `ctxspan span --text` и дописывает JSON в system до модели. Если якоря нет или граф его не знает, в промпт ничего не добавляется. Если бинарник не запустился или графа нет, в system попадает одна строка с ошибкой.

Файл [`.opencode/plugins/ctxspan.ts`](../.opencode/plugins/ctxspan.ts) в этом репозитории — исходник, который `setup` копирует. `DEFAULT_BIN` в копии заменяется на абсолютный путь. Каталог сессии — корень, откуда OpenCode открыл проект, чтобы walk-up нашёл `.ctxspan/graph.db`.

OpenCode 2: хуки `prompt` (прогрев), `context` и `compaction` (пакет в `system` как `{ type: "text", text }`). OpenCode 1.18.29+: тот же файл, метод `server()` (`chat.message`, `experimental.chat.system.transform`, `experimental.session.compacting`). Текст сообщения пользователя плагин не переписывает.

Перекрытия: `CTXSPAN_BIN`, `CTXSPAN_SPAN_BUDGET` (1…200, по умолчанию 40), `CTXSPAN_SPAN_TIMEOUT_MS` (по умолчанию 8000). Те же поля можно передать как options плагина: `bin`, `budget`, `timeoutMs`.

Проверка файла без OpenCode: `node --experimental-strip-types --test plugins/opencode/ctxspan.test.ts`.

---

## Связанные документы

- [V0.7.md](V0.7.md)
- [V0.1.md](V0.1.md)
- [V0.2.md](V0.2.md)
- [V0.3.md](V0.3.md)
- [DEV.md](DEV.md)
