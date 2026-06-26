# Название проекта

> **Рабочее имя: ctxspan** (2025-06-26).  
> **Перед релизом** — повторная проверка конфликтов и fit с продуктом; имя может измениться.  
> **Repo на GitHub пока:** `graph-ai`.

**ctx** = context (контекст для агента), **span** = короткий «пролёт» — не весь репо, а нужный кусок графа (меньше токенов).

> Ниша «граф кода + MCP + меньше токенов» переполнена — таблица конфликтов ниже.

## Что должно отражать имя

1. Граф связей (код + система)
2. Меньше токенов — MCP отдаёт JSON, не файлы
3. Короткая CLI: `xxx index`, `xxx serve`

---

## ⚠️ Занято — не использовать

Проверено (GitHub / npm / PyPI / продукты). Конфликт **прямой** или **очень близкий**.

| Имя | Что это | Почему нельзя |
|-----|---------|---------------|
| **graphpack** | GraphQL-сервер (npm, 9k★), Python graph compression | Другое значение «graph», npm занят |
| **leangraph** | Graph DB + Cypher, [leangraph.io](https://leangraph.io) | Почти наш стек (SQLite + graph) |
| **ctxpack** | [ctxpack.com](https://ctxpack.com) — MCP context packs для агентов | **Та же идея**: упаковка контекста + MCP |
| **ctxgraph** | [Rust MCP + SQLite + knowledge graph для агентов](https://github.com/rohansx/ctxgraph) | **Прямой конкурент** |
| **codegraph** | Несколько MCP-серверов ([suatkocar](https://github.com/suatkocar/codegraph), [symgraph](https://github.com/grahambrooks/symgraph), …) | Занятая ниша |
| **graphgate** | Apollo Federation / GraphQL gateway | GraphQL, не наш домен |
| **graphlite** | Embedded graph DB (ISO GQL) | Graph database |
| **graft** | [flyingrobots/graft](https://github.com/flyingrobots/graft) MCP + [amaar-mc/graft](https://github.com/amaar-mc/graft) | MCP + контекст для агентов |
| **skim** / **graphskim** | [dean0x/skim](https://github.com/dean0x/skim) — сжатие контекста, Rust | Токены + агенты; skim-rs = fuzzy finder |
| **repograph** | [repograph.ai](https://repograph.ai) — 30+ MCP tools | Коммерческий конкурент |
| **Graphify** | Огромный OSS (60k+★) — code → knowledge graph | Та же pitch |
| **GraphLens** | Референс проекта | Занято |
| **ripple** | Ripple (блокчейн) | Trademark |
| **graph-ai** | Generic | Ничего не говорит |

### Прямые конкуренты (имя не брать, но знать для позиционирования)

| Проект | Отличие от нас (целевое) |
|--------|--------------------------|
| ctxgraph | Эпизоды/сущности LLM; мы — **статический** код + **система** (API, БД, очереди) |
| code-graph-mcp | В основном AST/callers; мы — **cross-domain** blast radius |
| GraphLens | Code graph; мы — system graph |
| skim | Сжимает **файлы**; мы — **граф запросов** (callers, route→DB) |
| graft | Read policy / outlines; мы — **явный граф + system extractors** |

---

## Стратегия выбора

1. **Не склеивать** `graph` + популярное слово (`pack`, `lean`, `gate`, `lite`) — всё занято.
2. Предпочитать **редкие** или **составные** слова: `ctxspan`, `grapnel`, `graphfold`.
3. Перед финалом: `crates.io`, GitHub, npm, Google, trademark.
4. MCP в название **не** класть — в tagline.
5. Папка данных: нейтральная **`.graph/`**, конфиг: **`{имя}.yaml`**.

---

## Кандидаты: похоже свободны (проверить перед финалом)

По `cargo search` (март 2026) — **нет** одноимённых популярных crates. GitHub — ручная проверка нужна.

### Рекомендуемые (короткие + смысл + токены)

| Имя | CLI | Смысл | Про токены |
|-----|-----|-------|------------|
| **ctxspan** | `ctxspan serve` | span = короткий «пролёт» контекста | явно «не весь репо, а span» |
| **graphfold** | `graphfold serve` | fold = сложить репо в компактный граф | «свернуть» в мало JSON |
| **linkspan** | `linkspan serve` | span связей в системе | связи, не файлы |
| **grapnel** | `grapnel serve` | grapnel = крюк, зацепиться за репо | запоминается, редкое слово |

### Альтернативы (свободнее, но менее очевидны)

| Имя | Смысл |
|-----|-------|
| **graphweft** | weft = «уток» в ткани; сотканный граф |
| **ctxfold** | сложить контекст |
| **sinew** | «связка» частей системы |
| **stackspan** | охват стека (код + infra) |

### Отложено / слабее

| Имя | Проблема |
|-----|----------|
| graphmcp, ctxmcp | MCP в имени устареет |
| token*, tok* | ассоциация с billing/blockchain |
| *graph (generic) | десятки конкурентов |

---

## Топ-3 с учётом конфликтов

| # | Имя | Почему |
|---|-----|--------|
| 1 | **ctxspan** | Коротко; context + span (мало токенов); не занято крупными игроками |
| 2 | **graphfold** | Ясно: граф + «сложить»; хорошо для MCP pitch |
| 3 | **grapnel** | Уникально; «зацепить» нужное из репо; 7 букв |

**Отклонены после проверки:** graphpack, leangraph, ctxpack, ctxgraph, graft, graphgate, graphlite.

---

## Tagline (примеры)

**ctxspan:**
> Короткий контекст для агента: граф связей кода и системы через MCP.

**graphfold:**
> Сложи репозиторий в граф — отдавай агенту десятки узлов, не тысячи строк.

**grapnel:**
> MCP-сервер: зацепись за нужные связи в коде и инфраструктуре.

---

## Чеклист перед финальным именем

- [ ] [crates.io](https://crates.io) — `cargo search {имя}`
- [ ] GitHub — `{имя}`, `{имя}-mcp`, org `{имя}`
- [ ] npm — на случай будущего tooling
- [ ] Google: `"{имя}" MCP code graph`
- [ ] USPTO / trademark (если серьёзный OSS)
- [ ] Как звучит по-русски
- [ ] `xxx serve` в Cursor config — не длинно

---

## После финализации (не сейчас)

| Сейчас | При релизе (если останется ctxspan) |
|--------|-------------------------------------|
| repo `graph-ai` | `ctxspan` |
| docs «graph-ai» | единообразно `ctxspan` |
| — | финальный чеклист конфликтов ниже |

---

## Решение

| Поле | Значение |
|------|----------|
| **Рабочее имя** | **ctxspan** |
| Crate (план) | `ctxspan` |
| Repo (сейчас) | `graph-ai` |
| Конфиг (план) | `ctxspan.yaml` |
| Папка данных (план) | `.graph/` |
| Пересмотр | **перед v0.1 release** |
| Дата фиксации | 2025-06-26 |
| Tagline (черновик) | Короткий контекст для агента: граф связей кода и системы через MCP. |
