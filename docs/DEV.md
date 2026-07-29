# Разработка — ctxspan

> Как вести работу над репозиторием, чтобы **любой** ИИ (Cursor, OpenCode, Claude, GLM…) понимал контекст без истории чата.

См. также: [AGENTS.md](../AGENTS.md), [STATUS.md](STATUS.md).

---

## Источник правды

| Что | Где |
|-----|-----|
| Текущий статус | [STATUS.md](STATUS.md) |
| Scope версии | [V0.2.md](V0.2.md) (закрыта: [V0.1.md](V0.1.md)) |
| Продукт и roadmap | [PROJECT_OVERVIEW.md](PROJECT_OVERVIEW.md) |
| Архитектура | [KNOWLEDGE_BASE.md](KNOWLEDGE_BASE.md) |
| История изменений кода | git log / PR |

**Не использовать** как статус: история чата, память модели, только `.cursor/rules` без markdown в git.

---

## Workflow сессии

```
1. Прочитать AGENTS.md → STATUS.md → V0.2.md
2. Взять одну задачу из STATUS → «Дальше»
3. Реализовать минимальный diff
4. cargo test / ctxspan check (когда есть)
5. Обновить STATUS.md
6. Коммит — только по запросу пользователя
```

### Промпт для старта (копировать в любой IDE)

```
Прочитай AGENTS.md и docs/STATUS.md. 
Выполни следующую незавершённую задачу из раздела «Дальше». 
По завершении обнови docs/STATUS.md.
```

---

## Ветки и коммиты

| Правило | Детали |
|---------|--------|
| Основная ветка | `main` |
| Фичи | `feat/краткое-описание` или работа в main до первого релиза |
| Коммиты | Только по явной просьбе пользователя |
| Сообщения | Imperative, на английском или русском — как принято в repo; 1–2 предложения, фокус на «зачем» |
| Pre-commit | Не обходить hooks без просьбы |

---

## Definition of Done

### v0.2 (текущая)

Задача считается выполненной, если:

1. Соответствует scope [V0.2.md](V0.2.md) (не тянет v0.3+).
2. `cargo build` и `cargo test` проходят; `ctxspan check fixtures/golden/v0.1-rust.json` — без регрессии.
3. Для extractors / graph — эталон обновлён или добавлен ([GOLDEN_GRAPH.md](GOLDEN_GRAPH.md)).
4. Id узлов по [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) обновлён: задача отмечена, «Последняя сессия» заполнена.

Релиз v0.2 — когда выполнен **весь** чеклист в [V0.2.md § «v0.2 готова»](V0.2.md#критерии-v02-готова).

### v0.1 (закрыта)

1. Соответствует scope [V0.1.md](V0.1.md).
2. `cargo build` и `cargo test` проходят.
3. Эталон / golden по [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md).
4. Id узлов по [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) обновлён.

Релиз v0.1 — чеклист [V0.1.md § «v0.1 готова»](V0.1.md#критерии-v01-готова) ✅.

---

## Когда обновлять какой документ

| Событие | Документ |
|---------|----------|
| Закончили задачу / сессию | **STATUS.md** |
| Изменился scope версии | **V0.2.md** (или V0.x.md) |
| Архитектурное решение | **KNOWLEDGE_BASE.md** (ADR) или `docs/adr/NNN-title.md` |
| Новый extractor | **EXTRACTORS.md** + код |
| Новый kind узла | **NODE_IDS.md** |
| Смена roadmap / целевого стека | **PROJECT_OVERVIEW.md**, README |
| Закрытый продуктовый вопрос | **OPEN_QUESTIONS.md** (редко) |

---

## Структура кода

> **Решение:** Cargo workspace. Подробно: [RUST_WORKSPACE.md](RUST_WORKSPACE.md).

```
graph-ai/
  Cargo.toml                 # [workspace]
  crates/
    ctxspan/                   # binary — CLI
    ctxspan-core/              # IR, SQLite, Extractor trait, queries
    ctxspan-config/            # ctxspan.yaml
    ctxspan-extract-rust/      # v0.1
    ctxspan-mcp/               # v0.1 — rmcp
    # v0.2+: ctxspan-extract-ts, -sql, -mongo, -env
    # v0.3+: ctxspan-extract-express, -nestjs, -graphql, -react
  fixtures/
```

```bash
cargo build                  # весь workspace
cargo test --workspace
cargo fmt --all              # 2 пробела (rustfmt.toml)
cargo run -p ctxspan -- --help
```

Новый extractor = новый crate `ctxspan-extract-*`, member в workspace, dep в `ctxspan` CLI.

---

## Тестирование

| Уровень | Как |
|---------|-----|
| Unit | `cargo test` в crates |
| Graph regression | `ctxspan index fixtures/rust-mini && ctxspan check fixtures/golden/v0.1-rust.json` |
| Dogfooding | Локально index [mini-redis](https://github.com/tokio-rs/mini-redis), `.graph/` в gitignore |
| MCP | `ctxspan serve` + конфиг Cursor ([CONFIG.md](CONFIG.md)) |

---

## Cursor (опционально)

Правило `.cursor/rules/project.mdc` (`alwaysApply: true`) дублирует только ссылку на `AGENTS.md` и `STATUS.md`.  
Вся суть — в markdown в git, не в rules.

---

## Язык

- Документация для людей и агентов в этом repo — **русский**, если не оговорено иначе.
- Идентификаторы в коде, коммиты, kind узлов — **английский**.

## Форматирование Rust

- **2 пробела** — `rustfmt.toml` в корне (`tab_spaces = 2`).
- Перед коммитом: `cargo fmt --all`.
- IDE: `.editorconfig` для согласованности с rustfmt.
