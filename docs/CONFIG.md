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
ctxspan init          # создать .ctxspan/ctxspan.yaml
ctxspan init --force  # перезаписать конфиг
ctxspan index
```

Путь к конфигу по умолчанию: **`.ctxspan/ctxspan.yaml`**.  
Переопределение: `ctxspan --config /path/to/ctxspan.yaml index`.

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
| `ignore` | см. init | Плюс `.gitignore` при index |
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

`.ctxspan/` — добавить в `.gitignore` проекта (или `ctxspan init` напомнит).

---

## MCP в Cursor

```json
{
  "mcpServers": {
    "ctxspan": {
      "command": "/path/to/ctxspan",
      "args": ["serve"],
      "cwd": "/path/to/indexed/repo"
    }
  }
}
```

`cwd` — репо, где есть `.ctxspan/graph.db` после `index`.

---

## Поля v0.2+ (зарезервировано)

```yaml
# extractors: [pg-queries, mongodb-queries, env-vars]
# index: { incremental: true }
# mcp: { result_limit: 50 }
```

---

## Связанные документы

- [V0.1.md](V0.1.md)
- [DEV.md](DEV.md)
