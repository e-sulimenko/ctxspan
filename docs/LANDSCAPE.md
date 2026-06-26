# Ландшафт инструментов — ctxspan

GraphLens, конкуренты и место ctxspan. Обновлять по мере появления новых проектов.

> ctxspan **не** форк GraphLens — используем как **референс** архитектуры «граф + MCP».

---

## GraphLens (референс)

[github.com/Neko1313/graphlens](https://github.com/Neko1313/graphlens)

### Архитектура (упрощённо)

```
Repository
    → Language adapters (tree-sitter + resolver per language)
    → Graph IR
    → JSON / Neo4j / Visualizer / MCP Server
```

### Что индексирует

Файлы, модули, функции, классы, импорты, вызовы, наследование, ссылки — единый IR на разных языках.

### Разрешение ссылок

Помимо tree-sitter, для части языков: **rust-analyzer**, **tsc**, **gopls**, **ty** (Python).

### MCP tools (пример)

`find`, `callers`, `callees`, `references`, `neighbors`, `boundaries`, `communicates_with`, `stats`

### Плюсы / минусы (по состоянию на момент обсуждения)

| Плюсы | Минусы |
|-------|--------|
| Чистая архитектура, MCP, Neo4j | Молодой проект, мало интеграций |
| Несколько языков | Не system graph (нет БД/очередей из коробки) |
| Визуализация | Зависимость от Neo4j опционально тяжела |

### Что берём в ctxspan

- Идея **MCP + граф** вместо grep по всему репо
- tree-sitter + best-effort resolution
- Базовые tools: find, callers, callees, references

### Что не копируем

- Neo4j по умолчанию → **SQLite + `.graph/`**
- Гонка за количеством языков → **Rust first**, system graph как differentiator
- Полный clone feature set

---

## Таблица конкурентов

| Инструмент | Фокус | MCP | System graph | Заметка |
|------------|-------|-----|--------------|---------|
| **GraphLens** | Multi-lang code graph | ✅ | ❌ | Референс |
| **CodeGraphContext** | Code graph, incremental, Neo4j | ✅ | ❌ | Близкий конкурент L0–L1 |
| **ctxgraph** | Rust, SQLite, KG для агентов | ✅ | частично | Эпизоды/LLM extraction |
| **codegraph** (несколько repos) | Callers, impact, 32 langs | ✅ | ❌ | [suatkocar/codegraph](https://github.com/suatkocar/codegraph) |
| **code-graph-mcp** | AST graph, HTTP routes | ✅ | частично | Rust, активный |
| **Graphify** | Code → KG, token savings | ? | частично | Очень популярен |
| **Sourcegraph / Cody** | SCIP, search, embeddings | ✅ | ❌ | Enterprise, часть paid |
| **Continue.dev** | Index + embeddings | ✅ | ❌ | Слабее graph |
| **Aider** | Эвристики файлов | ❌ | ❌ | Малые репо |
| **skim** | Сжатие файлов/AST для агентов | hooks | ❌ | Токены, не graph queries |
| **graft** | Context governor, MCP | ✅ | ❌ | Read policy, не blast radius |
| **ctxpack** | Context packs, MCP | ✅ | ❌ | Enterprise packs |
| **repograph** | 30+ MCP tools | ✅ | частично | Коммерческий |
| **GraphLens / OpenGrok / SCIP / LSIF** | Индексирование | через обёртки | ❌ | Инфраструктура |
| **ctxspan** (мы) | Code + **system** graph, MCP | ✅ (v0.1) | **цель** | Один binary, Rust |

Полный список имён, которые **заняты** — [NAMING.md](NAMING.md).

---

## Позиционирование ctxspan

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

**Одной фразой:** ctxspan — MCP-слой **короткого контекста** (span): граф связей кода **и** системы, не замена Cursor.

**Killer questions (v0.2+):**

- что может сломаться, если удалить `users.user_id`?
- кто читает env `JWT_SECRET`?
- кто consumer топика / очереди?

---

## Рекомендуемый pipeline (для пользователя ctxspan + Cursor)

Не «только ctxspan», а связка:

1. **Cursor** — семантический поиск по репо (embeddings в IDE)
2. **ctxspan MCP** — callers, neighbors, blast_radius (структура)
3. **Агент** — открывает только нужные файлы по `path` + `span`

Для v0.1 достаточно шагов 2–3 на Rust-коде.

---

## Инфраструктурные форматы (не MCP напрямую)

| Формат | Назначение |
|--------|------------|
| **SCIP** / **LSIF** | Индекс символов; основа Sourcegraph, многих IDE |
| **Kythe** | Google, семантический индекс |
| **OpenGrok** | Поиск по коду в enterprise |

ctxspan может **в будущем** принимать SCIP как вход (см. OPEN_QUESTIONS OQ-5), но не в v0.1.

---

## Когда пересматривать этот документ

- Перед публичным релизом ctxspan
- При появлении сильного конкурента с system graph
- При смене позиционирования

---

## Ссылки

- [GraphLens](https://github.com/Neko1313/graphlens)
- [Model Context Protocol](https://modelcontextprotocol.io/)
- [tree-sitter](https://tree-sitter.github.io/)
- [SCIP](https://about.sourcegraph.com/blog/introducing-scip)
- [BACKGROUND.md](BACKGROUND.md)
