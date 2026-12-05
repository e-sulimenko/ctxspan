# Background and rationale — ctxspan

Where the idea came from, why a graph rather than grep or RAG alone, and what ctxspan is **not**.

> The original unstructured dialogue was removed; only what remains relevant to the project is kept here.

---

## Origin of the idea

1. We discussed [GraphLens](https://github.com/Neko1313/graphlens) — a dependency graph + MCP for LLMs.
2. Conclusion: the idea of **graph + MCP + token savings** is right, but **there is no need to clone GraphLens** (~80% of its code is languages, Neo4j, visualization, export).
3. The next step in the thinking: not just a **code graph**, but a **graph of the whole system** — code ↔ API ↔ DB ↔ queues ↔ env.
4. The project took shape as **ctxspan**: a short context (span) for an agent over MCP.

---

## What ctxspan is not

| | GraphLens / code graph | ctxspan (goal) |
|---|------------------------|----------------|
| Scope | Mostly code | Code + infrastructure |
| Position | A separate indexer | A layer on top of Cursor, not an IDE replacement |
| Storage | Often Neo4j | SQLite + `.graph/` |
| v1 languages | Many at once | Rust → TS/JS → React, as plugins |
| Name | — | ctxspan (working name, see [NAMING.md](NAMING.md)) |

---

## Why an agent needs a graph (token savings)

**Without a graph**, on a large repo an agent often:

```
grep → open 20 files → grep → …
```

On a repository of about **15k files / 3M lines** this burns context.

**With a graph (MCP):**

```
find(process_order) → callers() → callees() → references()
```

The answer is **a dozen nodes** (JSON), not thousands of lines. Context can shrink **several times over**.

That is exactly why ctxspan is **MCP-first**: the primary user is an agent in Cursor, not a human in a terminal.

---

## When a graph actually helps

| Repo size | Benefit |
|-------------|--------|
| < ~30k lines | Little; reading code directly is easier |
| 100k–500k LOC | Noticeable: "who calls this?", "can this be deleted?", package dependencies |
| Monorepo (backend + frontend + shared) | Very useful with a cross-language graph (v0.2+) |

Typical questions:

- who uses this function?
- can this type be deleted?
- what will a change to a column / env var / topic affect? (v0.2+, system graph)

---

## A graph does not replace RAG

**The best scheme (v0.3+):**

```
Semantic search (embeddings)  →  find a candidate
        ↓
Graph (ctxspan MCP)           →  expand neighbors, callers, blast radius
        ↓
Agent                        →  open 5–8 files, not 50
```

| Approach | Strong at | Weak at |
|--------|---------|--------|
| grep | Exact text | No structure, noise |
| RAG (vectors) | "Where is JWT authorization?" | Dependency chains |
| Graph (ctxspan) | callers, impact, route→DB | No "meaning" without a name/relation |

In v0.1–v0.2 ctxspan does **not** do embeddings — we rely on Cursor; the graph **complements**, it does not replace.

---

## Limits of static analysis

The graph does **not** see:

| Situation | Example |
|----------|--------|
| Reflection / eval / dynamic import | A call by string |
| Macros | `macro_rules!`, derive |
| Business rules | "if VIP — another branch" |
| Semantics without a relation in code | "where JWT" without explicit naming |

**ctxspan policy:** 80–90% accuracy is enough; gaps are marked with `confidence` and `partial`; the agent reads the file via `span`.

---

## Implementation complexity (estimate from the discussion)

| Part | Complexity | Comment |
|-------|-----------|-------------|
| Parsing (tree-sitter) | ★★★ | Fast; Rust is well supported |
| Symbol extraction | ★★★★ | fn, struct, trait, span, module |
| Graph construction (nodes/edges) | ★★ | Trivial |
| **Reference resolution** | ★★★★★ | "Which `foo()` exactly?" — needs rust-analyzer / tsc or best effort |
| MCP, CLI, SQLite | ★★★ | rmcp, clap — solvable |

**Project decision:** v0.1 = tree-sitter + simple `mod`/`use`; rust-analyzer — if accuracy is not enough ([V0.1.md](V0.1.md)).

Pipeline core:

```
CLI → file walk → parser → IR → graph builder → SQLite → query → MCP
```

---

## Why Rust for ctxspan

- a single static binary (`cargo install`);
- fast FS walk (rayon, walkdir);
- ecosystem: tree-sitter, ignore, notify, serde, tokio, rmcp;
- language adapters are separate crates.

Python equivalents (GraphLens) are heavier to install and distribute.

---

## Key insight: system graph

GraphLens and similar tools mostly build a **code dependency graph**.

ctxspan aims at a **knowledge graph of the system**:

```
POST /users → create_user() → table users → topic user.created → consumer
```

Questions ctxspan wants to answer (not only in v0.1):

- which endpoints will a change to the `users` schema affect?
- which services use Kafka topic X?
- which env vars affect authorization?
- blast radius when a column is deleted

More: [KNOWLEDGE_BASE.md](KNOWLEDGE_BASE.md), [SCENARIOS.md](SCENARIOS.md), [EXTRACTORS.md](EXTRACTORS.md).

---

## Timeline estimates (from early discussion vs current ones)

| Source | MVP |
|----------|-----|
| Early optimism (with LLM help) | 2–3 weeks full-time |
| **Current estimate** ([V0.1.md](V0.1.md)) | 4–6 weeks for v0.1 Rust; 8–12 weeks to a v0.2 slice |

LLMs speed up boilerplate (CLI, schema, MCP), but **resolution and extractors** are mostly manual work.

---

## Related documents

- [LANDSCAPE.md](LANDSCAPE.md) — GraphLens and competitors
- [KNOWLEDGE_BASE.md](KNOWLEDGE_BASE.md) — architecture, roadmap
- [V0.1.md](V0.1.md) — scope of the first version
