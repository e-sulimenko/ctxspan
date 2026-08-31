# Rust workspace — структура репозитория

> **Решение:** Cargo **workspace** с отдельными crates.  
> **ADR:** [KNOWLEDGE_BASE.md § ADR-016](KNOWLEDGE_BASE.md#adr-016-cargo-workspace).  
> **Статус:** принято; миграция из single-crate — перед задачей 3 (config).

---

## Зачем workspace, а не один crate

| Фактор | Один crate | Workspace |
|--------|------------|-----------|
| Roadmap v0.1 → v0.3 | 10+ extractors, MCP, CLI, storage | ✅ изоляция по crate |
| [EXTRACTORS.md](EXTRACTORS.md), ADR | «язык/фреймворк = отдельный crate» | ✅ напрямую |
| Время сборки | каждый раз весь монолит | ✅ инкрементально по crates |
| Тесты | golden + unit в куче | ✅ `cargo test -p ctxspan-extract-rust` |
| v0.4+ плагины | feature flags hell | ✅ опциональные members / deps |
| v0.1 сейчас | проще старт | ⚠️ 3–4 crate достаточно, не 15 пустых |

**Вывод:** один crate в корне — нормален на 1–2 дня; для roadmap ctxspan workspace **нужен**.  
Не создавать сразу все будущие crates — только **скелет v0.1** + зафиксированные имена на v0.2–v0.3.

---

## Принципы

1. **Тонкий binary** — `crates/ctxspan/` только CLI + orchestration (index, query, serve).
2. **Ядро без extractors** — `ctxspan-core`: IR, SQLite, trait `Extractor`, обход графа.
3. **Один extractor = один crate** — `ctxspan-extract-rust`, позже `-ts`, `-express`, …
4. **Зависимости направлены внутрь:** extractors → core; cli → core + config + extractors + mcp.
5. **Нет циклов:** `core` не знает про clap, rmcp, tree-sitter.
6. **Workspace root** — только `[workspace]`, без `[package]`.

---

## Дерево репозитория (целевое)

```
graph-ai/
  Cargo.toml                 # [workspace]
  crates/
    ctxspan/                 # binary `ctxspan` — CLI entry
    ctxspan-core/            # IR, graph DB, indexer, Extractor trait
    ctxspan-config/          # ctxspan.yaml
    ctxspan-extract-rust/    # v0.1 rust-core + v0.2 axum-routes
    ctxspan-mcp/             # v0.1 (rmcp), подключается к core
    ctxspan-extract-sql/     # v0.2 sql-migrations + pg-queries ✅
    ctxspan-extract-ts/      # v0.2 typescript-core ✅
    ctxspan-extract-mongo/   # v0.2 mongodb-queries ✅
    ctxspan-extract-env/     # v0.2 env-vars ✅
    ctxspan-extract-express/ # v0.3 express-routes ✅
    ctxspan-extract-nestjs/  # v0.3 nestjs-routes ✅
    ctxspan-extract-graphql/ # v0.3 graphql ✅
    ctxspan-extract-react/   # v0.3 react-components ✅
    ctxspan-extract-sequelize # v0.4 sequelize ✅
    ctxspan-extract-kafka    # v0.4 kafkajs ✅
    ctxspan-extract-prisma   # v0.5 prisma ✅
    ctxspan-extract-typeorm  # v0.5 typeorm ✅
    ctxspan-extract-nextjs   # v0.5 nextjs ✅
    ctxspan-extract-rabbitmq # v0.5 rabbitmq ✅
    ctxspan-extract-clickhouse # v0.5 clickhouse ✅; v0.8 .rs
    ctxspan-extract-fastify    # v0.5 fastify ✅
    ctxspan-extract-redux      # v0.8 redux / toolkit ✅
    # http-client — в ctxspan-extract-ts (не отдельный crate)
  fixtures/
  docs/
```

Crates v0.3 **не добавлять в workspace**, пока не начата реализация — иначе шум и пустые `Cargo.toml`. `ctxspan-extract-express` ✅ (#1), `ctxspan-extract-nestjs` ✅ (#3), `ctxspan-extract-graphql` ✅ (#4), `ctxspan-extract-react` ✅ (#5).

---

## Crates v0.1 (минимальный workspace)

| Crate | Тип | Ответственность |
|-------|-----|-----------------|
| **ctxspan-core** | lib | `Node`, `Edge`, `NodeId`, kinds; `GraphStore` (SQLite); `Indexer`; trait `Extractor`; query API (callers, …) |
| **ctxspan-config** | lib | Parse/load `ctxspan.yaml`, defaults ([CONFIG.md](CONFIG.md)) |
| **ctxspan-extract-rust** | lib | tree-sitter Rust, узлы + IMPORTS + CALLS; axum-routes: route → HANDLES |
| **ctxspan-extract-sql** | lib | sql-migrations + pg-queries: migration/table/column, fn→READS/WRITES |
| **ctxspan-extract-ts** | lib | typescript-core: TS/JS mod/fn/class, IMPORTS/CALLS; v0.3: http-client (fetch/axios → CALLS route/gql) |
| **ctxspan-extract-mongo** | lib | mongodb-queries: collection nodes, fn→READS/WRITES |
| **ctxspan-extract-env** | lib | env-vars: env nodes, fn→READS, file→DOCUMENTS |
| **ctxspan-extract-express** | lib | express-routes: `app.get/post` → `route` + HANDLES |
| **ctxspan-extract-nestjs** | lib | nestjs-routes: `@Controller` + `@Get/@Post` → `route` + HANDLES |
| **ctxspan-extract-graphql** | lib | graphql: Nest `@Query/@Mutation` → RESOLVES; `.graphql` types |
| **ctxspan-extract-react** | lib | react-components: PascalCase+JSX → component; useXxx → hook; RENDERS, USES_HOOK |
| **ctxspan-extract-sequelize** | lib | sequelize: `@Table` / `tableName` → `table:` + READS/WRITES |
| **ctxspan-extract-kafka** | lib | kafkajs: литерал topic → PUBLISHES / CONSUMES |
| **ctxspan-extract-prisma** | lib | prisma: schema.prisma → table/column; client findMany/create → READS/WRITES |
| **ctxspan-extract-typeorm** | lib | typeorm: @Entity → table/column; getRepository / InjectRepository → READS/WRITES |
| **ctxspan-extract-nextjs** | lib | nextjs: App/Pages file path → route + HANDLES |
| **ctxspan-extract-rabbitmq** | lib | rabbitmq: amqplib exchange/queue/binding + PUBLISHES/CONSUMES/BINDS |
| **ctxspan-extract-clickhouse** | lib | clickhouse: MergeTree → ch_table/ch_column; MV; TS client + `.rs` clickhouse-rs query |
| **ctxspan-extract-fastify** | lib | fastify: get/post/route + register prefix → route HANDLES |
| **ctxspan-extract-redux** | lib | redux: `createSlice` / `combineReducers` / `useSelector` → `slice:` + READS |
| **ctxspan-mcp** | lib | rmcp server, tools → core query API |
| **ctxspan** | bin | clap, subcommands, вызывает core / mcp |

Crates **v0.3** (ещё не members): нет. Extractor `http-client` — модуль в `ctxspan-extract-ts`.

### Граф зависимостей (v0.1)

```mermaid
flowchart BT
  CLI[ctxspan bin]
  MCP[ctxspan-mcp]
  RUST[ctxspan-extract-rust]
  CFG[ctxspan-config]
  CORE[ctxspan-core]

  CLI --> MCP
  CLI --> RUST
  CLI --> SQL[ctxspan-extract-sql]
  CLI --> TS[ctxspan-extract-ts]
  CLI --> MONGO[ctxspan-extract-mongo]
  CLI --> ENV[ctxspan-extract-env]
  CLI --> EXPRESS[ctxspan-extract-express]
  CLI --> NEST[ctxspan-extract-nestjs]
  CLI --> GQL[ctxspan-extract-graphql]
  CLI --> REACT[ctxspan-extract-react]
  CLI --> SEQ[ctxspan-extract-sequelize]
  CLI --> KAFKA[ctxspan-extract-kafka]
  CLI --> PRISMA[ctxspan-extract-prisma]
  CLI --> TYPEORM[ctxspan-extract-typeorm]
  CLI --> NEXT[ctxspan-extract-nextjs]
  CLI --> RMQ[ctxspan-extract-rabbitmq]
  CLI --> CH[ctxspan-extract-clickhouse]
  CLI --> FASTIFY[ctxspan-extract-fastify]
  CLI --> CFG
  CLI --> CORE
  MCP --> CORE
  RUST --> CORE
  SQL --> CORE
  TS --> CORE
  MONGO --> CORE
  ENV --> CORE
  EXPRESS --> CORE
  NEST --> CORE
  GQL --> CORE
  REACT --> CORE
  SEQ --> CORE
  KAFKA --> CORE
  PRISMA --> CORE
  TYPEORM --> CORE
  NEXT --> CORE
  RMQ --> CORE
  CH --> CORE
  FASTIFY --> CORE
  CFG --> CORE
```

---

## Что в каком crate (детально)

### ctxspan-core

```rust
// Публичный контракт — стабильный между версиями
pub struct Node { pub id, pub kind, pub name, pub path, ... }
pub struct Edge { pub src, pub dst, pub kind, pub confidence, ... }

pub trait Extractor {
    fn name(&self) -> &str;
    fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult>;
}

pub struct Indexer { ... }   // register extractors, run pipeline, write GraphStore
pub struct GraphStore { ... } // rusqlite + load into petgraph for queries
```

- Схема SQLite — только здесь.
- `petgraph` — только для query path (`serve`, MCP).
- Unit-тесты на IR и store без tree-sitter.

### ctxspan-config

- `Config::load(path) -> Config`
- Home yaml: `~/.ctxspan/ctxspan.yaml` (`version`, `ignore`, `index.incremental`). Нет `languages`. `graph.db` только в `<repo>/.ctxspan/`.
- Без зависимости от extractors.

### ctxspan-extract-rust

- Единственное место с `tree-sitter-rust`.
- `RustExtractor` (`rust-core`): узлы + IMPORTS + CALLS.
- `AxumRoutesExtractor` (`axum-routes`): `.route(path, method(handler))` → `route:*` + HANDLES (после rust-core, seed `fn:*`).
- Возвращает `ExtractResult { nodes, edges }`, не пишет в SQLite напрямую.

### ctxspan-extract-sql

- Эвристический парсинг `.sql` migration-файлов (`CREATE TABLE`, `ALTER TABLE ADD COLUMN`).
- Extractor `sql-migrations`; pg-queries — задача #5 в том же crate.

### ctxspan-mcp

- Единственное место с `rmcp`.
- Tools: find, callers, … → делегирует в `ctxspan-core::query`.

### ctxspan (binary)

```rust
// main.rs — 5 строк
fn main() -> anyhow::Result<()> { ctxspan::run() }

// lib.rs в том же crate или mod cli
// match Command::Index => indexer.run(&config, path)
```

Пользователь по-прежнему: `cargo install --path crates/ctxspan` или `cargo build` из корня workspace.

---

## Когда добавлять новый crate

| Событие | Действие |
|---------|----------|
| Старт v0.1 | 4–5 crates (см. таблицу выше) |
| Новый extractor в roadmap | Новый `ctxspan-extract-*`, member в workspace, optional dep в CLI |
| Общая логика двух extractors | Вынести в `ctxspan-extract-common` (только если реально дублируется) |
| v0.4+ Kafka и т.д. | Отдельный crate, не тянуть в core |

---

## Workspace `Cargo.toml` (корень)

```toml
[workspace]
resolver = "2"
members = [
    "crates/ctxspan",
    "crates/ctxspan-core",
    "crates/ctxspan-config",
    "crates/ctxspan-extract-rust",
    "crates/ctxspan-extract-sql",
    "crates/ctxspan-extract-ts",
    "crates/ctxspan-extract-mongo",
    "crates/ctxspan-extract-env",
    "crates/ctxspan-mcp",
]

[workspace.package]
edition = "2021"
license = "MIT OR Apache-2.0"
version = "0.1.0"

[workspace.dependencies]
anyhow = "1"
clap = { version = "4", features = ["derive"] }
serde = { version = "1", features = ["derive"] }
serde_yaml = "0.9"
thiserror = "2"
```

Crates наследуют через `workspace = true`.

---

## Сборка и разработка

```bash
# из корня — всё
cargo build
cargo test --workspace

# один crate
cargo test -p ctxspan-core
cargo run -p ctxspan -- --help

# только затронутые (cargo автоматически)
cargo build -p ctxspan-extract-rust
```

### CI (позже)

```yaml
- run: cargo test --workspace
- run: cargo clippy --workspace -- -D warnings
```

---

## Миграция с текущего single-crate

**Статус:** ✅ выполнено (2026-07-05). Корневой `src/` удалён, код в `crates/`.

---

## Чего не делать

- ❌ 15 пустых crates «на будущее»
- ❌ Monorepo с frontend/backend репо пользователя — workspace только **код ctxspan**
- ❌ `ctxspan-core` → depends on extractors (цикл)
- ❌ Динамические `.so` plugins в v0.1 — достаточно compile-time optional crates

---

## Связанные документы

- [DEV.md](DEV.md) — workflow
- [EXTRACTORS.md](EXTRACTORS.md) — список extractors → crates
- [V0.1.md](V0.1.md) — порядок реализации
- [STATUS.md](STATUS.md) — текущий шаг миграции
