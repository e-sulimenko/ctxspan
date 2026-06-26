# Конфиг ctxspan.yaml

> **Продукт:** ctxspan (рабочее имя). Файл конфига: **`ctxspan.yaml`**.

Файл настроек в **корне индексируемого репозитория**.

Путь по умолчанию: `ctxspan.yaml`.  
Переопределение: `ctxspan --config /path/to/config.yaml index`.

---

## Минимальная схема (v0.1)

```yaml
version: 1
root: .
output: .graph
ignore:
  - target/
  - "**/node_modules/"
languages:
  - rust
```

---

## Значения по умолчанию

| Поле | Default | Комментарий |
|------|---------|-------------|
| `version` | — | Обязательно. Сейчас `1` |
| `root` | `.` | Директория, где лежит yaml |
| `output` | `.graph` | SQLite: `{output}/graph.db` |
| `ignore` | `[]` | Плюс `.gitignore` |
| `languages` | `[rust]` | v0.1 — только rust |

---

## Пример: mini-redis

```yaml
version: 1
root: .
output: .graph
ignore:
  - target/
languages:
  - rust
```

```bash
cd ~/code/mini-redis
ctxspan index
ctxspan stats
ctxspan callers set
```

`.graph/` — в `.gitignore` клона.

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

`cwd` — репо, где уже выполнен `index` (есть `.graph/graph.db`).

---

## Поля v0.2+ (зарезервировано)

```yaml
# extractors: [axum-routes, sql-migrations, env-vars]
# index: { incremental: true }
# mcp: { result_limit: 50 }
```

---

## Связанные документы

- [V0.1.md](V0.1.md)
- [NAMING.md](NAMING.md)
