# Tool landscape — ctxspan

GraphLens, competitors and where ctxspan fits. Update as new projects appear.

> ctxspan is **not** a GraphLens fork — we use it as an **architecture reference** for "graph + MCP".

---

## GraphLens (reference)

[github.com/Neko1313/graphlens](https://github.com/Neko1313/graphlens)

### Architecture (simplified)

```
Repository
    → Language adapters (tree-sitter + resolver per language)
    → Graph IR
    → JSON / Neo4j / Visualizer / MCP Server
```

### What it indexes

Files, modules, functions, classes, imports, calls, inheritance, references — a single IR across languages.

### Reference resolution

Besides tree-sitter, for some languages: **rust-analyzer**, **tsc**, **gopls**, **ty** (Python).

### MCP tools (example)

`find`, `callers`, `callees`, `references`, `neighbors`, `boundaries`, `communicates_with`, `stats`

### Pros / cons (as of the time of discussion)

| Pros | Cons |
|------|------|
| Clean architecture, MCP, Neo4j | Young project, few integrations |
| Several languages | Not a system graph (no DB/queues out of the box) |
| Visualization | The Neo4j dependency is optionally heavy |

### What we take into ctxspan

- The **MCP + graph** idea instead of grep across the whole repo
- tree-sitter + best-effort resolution
- Basic tools: find, callers, callees, references

### What we do not copy

- Neo4j by default → **SQLite + `.graph/`**
- A race for the number of languages → **Rust first**, system graph as the differentiator
- A full clone of the feature set

---

## Competitor table

| Tool | Focus | MCP | System graph | Note |
|------|-------|-----|--------------|------|
| **GraphLens** | Multi-lang code graph | ✅ | ❌ | Reference |
| **CodeGraphContext** | Code graph, incremental, Neo4j | ✅ | ❌ | Close competitor L0–L1 |
| **ctxgraph** | Rust, SQLite, knowledge graph for agents | ✅ | partially | Episodes/LLM extraction |
| **codegraph** (several repos) | Callers, impact, 32 langs | ✅ | ❌ | [suatkocar/codegraph](https://github.com/suatkocar/codegraph) |
| **code-graph-mcp** | AST graph, HTTP routes | ✅ | partially | Rust, active |
| **Graphify** | Code → knowledge graph, token savings | ? | partially | Very popular |
| **Sourcegraph / Cody** | SCIP, search, embeddings | ✅ | ❌ | Enterprise, partly paid |
| **Continue.dev** | Index + embeddings | ✅ | ❌ | Weaker graph |
| **Aider** | File heuristics | ❌ | ❌ | Small repos |
| **skim** | File/AST compression for agents | hooks | ❌ | Tokens, not graph queries |
| **graft** | Context governor, MCP | ✅ | ❌ | Read policy, not blast radius |
| **ctxpack** | Context packs, MCP | ✅ | ❌ | Enterprise packs |
| **repograph** | 30+ MCP tools | ✅ | partially | Commercial |
| **GraphLens / OpenGrok / SCIP / LSIF** | Indexing | through wrappers | ❌ | Infrastructure |
| **ctxspan** (us) | Code + **system** graph, MCP | ✅ (v0.1) | **goal** | Single binary, Rust |

The full list of names that are **taken** — [NAMING.md](NAMING.md).

---

## Positioning of ctxspan

```
                    code only          code + system
                         │                    │
  grep / read files      │                    │
                         │    GraphLens       │
                         │    codegraph       │    ctxspan (goal)
                         │    ctxgraph        │
                         │                    │
  RAG / embeddings  ─────┴────────────────────┴── hybrid (v0.3)
```

**In one phrase:** ctxspan is an MCP layer for **short context** (span): a graph of code **and** system relations, not a Cursor replacement.

**Killer questions (v0.2+):**

- what can break if `users.user_id` is deleted?
- who reads env `JWT_SECRET`?
- who is the consumer of the topic / queue?

---

## Recommended pipeline (for a ctxspan + Cursor user)

Not "ctxspan only", but a combination:

1. **Cursor** — semantic search across the repo (embeddings in the IDE)
2. **ctxspan MCP** — callers, neighbors, blast_radius (structure)
3. **Agent** — opens only the needed files by `path` + `span`

For v0.1 steps 2–3 on Rust code are enough.

---

## Infrastructure formats (not MCP directly)

| Format | Purpose |
|--------|---------|
| **SCIP** / **LSIF** | Symbol index; the basis of Sourcegraph and many IDEs |
| **Kythe** | Google, semantic index |
| **OpenGrok** | Code search in the enterprise |

ctxspan may **in the future** accept SCIP as input (see OPEN_QUESTIONS OQ-5), but not in v0.1.

---

## When to revisit this document

- Before a public ctxspan release
- When a strong competitor with a system graph appears
- When the positioning changes

---

## Links

- [GraphLens](https://github.com/Neko1313/graphlens)
- [Model Context Protocol](https://modelcontextprotocol.io/)
- [tree-sitter](https://tree-sitter.github.io/)
- [SCIP](https://about.sourcegraph.com/blog/introducing-scip)
- [BACKGROUND.md](BACKGROUND.md)
