# Project name

> **Working name: ctxspan** (2025-06-26).  
> **Before the release** — a re-check of conflicts and fit with the product; the name may change.  
> **GitHub repo for now:** `graph-ai`.

**ctx** = context (for an agent), **span** = a short "sweep" — not the whole repo, but the piece of the graph you need (fewer tokens).

> The "code graph + MCP + fewer tokens" niche is crowded — see the conflict table below.

## What the name should reflect

1. A graph of relations (code + system)
2. Fewer tokens — MCP returns JSON, not files
3. A short CLI: `xxx index`, `xxx serve`

---

## ⚠️ Taken — do not use

Checked (GitHub / npm / PyPI / products). The conflict is **direct** or **very close**.

| Name | What it is | Why we cannot use it |
|-----|---------|---------------|
| **graphpack** | GraphQL server (npm, 9k★), Python graph compression | A different meaning of "graph", npm is taken |
| **leangraph** | Graph DB + Cypher, [leangraph.io](https://leangraph.io) | Almost our stack (SQLite + graph) |
| **ctxpack** | [ctxpack.com](https://ctxpack.com) — MCP context packs for agents | **The same idea**: context packing + MCP |
| **ctxgraph** | [Rust MCP + SQLite + knowledge graph for agents](https://github.com/rohansx/ctxgraph) | **Direct competitor** |
| **codegraph** | Several MCP servers ([suatkocar](https://github.com/suatkocar/codegraph), [symgraph](https://github.com/grahambrooks/symgraph), …) | A taken niche |
| **graphgate** | Apollo Federation / GraphQL gateway | GraphQL, not our domain |
| **graphlite** | Embedded graph DB (ISO GQL) | Graph database |
| **graft** | [flyingrobots/graft](https://github.com/flyingrobots/graft) MCP + [amaar-mc/graft](https://github.com/amaar-mc/graft) | MCP + context for agents |
| **skim** / **graphskim** | [dean0x/skim](https://github.com/dean0x/skim) — context compression, Rust | Tokens + agents; skim-rs = fuzzy finder |
| **repograph** | [repograph.ai](https://repograph.ai) — 30+ MCP tools | Commercial competitor |
| **Graphify** | Huge OSS (60k+★) — code → knowledge graph | The same pitch |
| **GraphLens** | Project reference | Taken |
| **ripple** | Ripple (blockchain) | Trademark |
| **graph-ai** | Generic | Says nothing |

### Direct competitors (do not take the name, but know them for positioning)

| Project | Difference from us (target) |
|--------|--------------------------|
| ctxgraph | LLM episodes/entities; we are **static** code + **system** (API, DB, queues) |
| code-graph-mcp | Mostly AST/callers; we are **cross-domain** blast radius |
| GraphLens | Code graph; we are a system graph |
| skim | Compresses **files**; we are a **query graph** (callers, route→DB) |
| graft | Read policy / outlines; we are an **explicit graph + system extractors** |

---

## Selection strategy

1. **Do not glue** `graph` + a popular word (`pack`, `lean`, `gate`, `lite`) — all are taken.
2. Prefer **rare** or **compound** words: `ctxspan`, `grapnel`, `graphfold`.
3. Before the final decision: `crates.io`, GitHub, npm, Google, trademark.
4. Do **not** put MCP in the name — put it in the tagline.
5. Data directory: a neutral **`.graph/`**, config: **`{name}.yaml`**.

---

## Candidates: apparently free (check before the final decision)

By `cargo search` (March 2026) — **no** popular crates with the same name. GitHub — a manual check is needed.

### Recommended (short + meaning + tokens)

| Name | CLI | Meaning | About tokens |
|-----|-----|-------|------------|
| **ctxspan** | `ctxspan serve` | span = a short "sweep" of context | explicitly "not the whole repo, but a span" |
| **graphfold** | `graphfold serve` | fold = fold the repo into a compact graph | "collapse" into little JSON |
| **linkspan** | `linkspan serve` | a span of relations in the system | relations, not files |
| **grapnel** | `grapnel serve` | grapnel = a hook, to hook onto the repo | memorable, rare word |

### Alternatives (freer, but less obvious)

| Name | Meaning |
|-----|-------|
| **graphweft** | weft = the "weft" in fabric; a woven graph |
| **ctxfold** | fold the context |
| **sinew** | a "sinew" of the system's parts |
| **stackspan** | stack coverage (code + infra) |

### Deferred / weaker

| Name | Problem |
|-----|----------|
| graphmcp, ctxmcp | MCP in the name will age |
| token*, tok* | association with billing/blockchain |
| *graph (generic) | dozens of competitors |

---

## Top 3 given the conflicts

| # | Name | Why |
|---|-----|--------|
| 1 | **ctxspan** | Short; context + span (few tokens); not taken by big players |
| 2 | **graphfold** | Clear: graph + "fold"; good for the MCP pitch |
| 3 | **grapnel** | Unique; "hook" what you need out of the repo; 7 letters |

**Rejected after checking:** graphpack, leangraph, ctxpack, ctxgraph, graft, graphgate, graphlite.

---

## Tagline (examples)

**ctxspan:**
> A short context for an agent: a graph of code and system relations over MCP.

**graphfold:**
> Fold the repository into a graph — hand the agent dozens of nodes, not thousands of lines.

**grapnel:**
> An MCP server: hook onto the relations you need in code and infrastructure.

---

## Checklist before the final name

- [ ] [crates.io](https://crates.io) — `cargo search {name}`
- [ ] GitHub — `{name}`, `{name}-mcp`, org `{name}`
- [ ] npm — in case of future tooling
- [ ] Google: `"{name}" MCP code graph`
- [ ] USPTO / trademark (if serious OSS)
- [ ] How it sounds in Russian
- [ ] `xxx serve` in the Cursor config — not too long

---

## After finalization (not now)

| Now | At release (if it stays ctxspan) |
|--------|-------------------------------------|
| repo `graph-ai` | `ctxspan` |
| docs "graph-ai" | uniformly `ctxspan` |
| — | the final conflict checklist below |

---

## Decision

| Field | Value |
|------|----------|
| **Working name** | **ctxspan** |
| Crate (plan) | `ctxspan` |
| Repo (now) | `graph-ai` |
| Config (plan) | `ctxspan.yaml` |
| Data directory (plan) | `.graph/` |
| Review | **before the v0.1 release** |
| Fixed on | 2025-06-26 |
| Tagline (draft) | A short context for an agent: a graph of code and system relations over MCP. |
