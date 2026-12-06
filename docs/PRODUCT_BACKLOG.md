# Product backlog: the next level of ctxspan

> **Date:** 2026-12-04. **Status:** product owner proposal, not a closed phase and not a commitment.
> **Based on:** README, [PROJECT_OVERVIEW.md](PROJECT_OVERVIEW.md), [STATUS.md](STATUS.md) (v0.9.6), [GAPS.md](GAPS.md), [SCENARIOS.md](SCENARIOS.md), [USER_STORIES.md](USER_STORIES.md), [OPEN_QUESTIONS.md](OPEN_QUESTIONS.md), [VISUALIZE.md](VISUALIZE.md), the CLI/MCP/core/visualize code and dogfooding measurements.
>
> **How to read:** this is a queue of changes sorted by product value. The implementing agent takes the first unblocked item, breaks it into subtasks from the "How to do it" section, completes them and updates the status. Version numbers in this document do not matter: the order does.
>
> **Update 2026-12-05:** after checking v0.10.0 on `dmp-frontend` / `dmp-backend`, a priority list **P-18…P-36** was added — [PRODUCT_REVIEW_2026-12-05.md](PRODUCT_REVIEW_2026-12-05.md). P-18…P-25 are P0 blockers for the next release; they refine and in places replace P-11/P-24 (see §6 of the report). **2026-12-05 (evening): P-18…P-36 are implemented and re-checked on the same repos — §7 of the report; no critical/major findings remain.**

---

## 0. Quick route (for an agent that has no time to read everything)

1. **P-01** — `ctxspan impact`: diff/files → affected nodes. This is the core.
2. **P-02** — MCP `impact` and `context`: the same for the agent.
3. **P-03** — `setup` for Cursor/Claude/VS Code + `doctor`: so it can start at all.
4. **P-04** — demo + quickstart: so a person sees the value in 2 minutes.
5. **P-05** — GitHub Action with a PR comment: so impact reaches the reviewer.
6. **P-06/P-07** — severity/fail-on and `explain`: so the answer is short and explainable.

**Do not start** P-12 (Go), P-15 (OpenAPI), embeddings, HTTP MCP, tsc, lazy serve until wave 2 is closed and there is a separate request. Definition of Done — §9.3.

---

## 1. Short summary

ctxspan already does what most competitors do not:

- a single local binary with no server and no external DB;
- a knowledge graph of **code and system**: HTTP/GraphQL → handler → SQL/Mongo/ClickHouse → Kafka/RabbitMQ → env;
- 21 extractors, 12 MCP tools, 21 CLI commands;
- `path` + `line`, `confidence`, `provenance`, `partial`, `unlinked`, `stale`;
- an honest "possibly affected" wording instead of "safe";
- visualization, `watch`, `setup`, `upgrade`, multi-graph.

But the product is still a **graph engine**, not a working tool. Value is lost in four places:

1. **The question starts from a symbol, but the work starts from a change.** `find` / `callers` / `blast_radius` require a node name. In a PR, migration or incident the user has a `git diff`, a file and a line, not `fn:src/...#saveUser`. There is no "show what this diff touches" command.
2. **No embedding in the moment of decision.** Everything ends at "the agent can call MCP". No PR comment, CI gate, pre-commit, or report for the reviewer. Value appears only after someone has already remembered ctxspan.
3. **Incompleteness looks like emptiness.** An empty `blast_radius` is easy to read as "nothing is affected". Test files add noise. For ORMs the graph often knows the table but not the field. `this._model` in a base CRUD service leaves 21 collections and 37 of 47 routes without data on dmp-backend.
4. **Distribution and coverage are narrow.** `setup` installs only OpenCode. Cursor, Claude Code, VS Code, Windsurf, CI — manually. A new language (Go) requires core changes. No package managers.

**The bet:** turn ctxspan from "ask the graph" into **"show what this change affects" — before it lands in main**. This is one vertical slice:

```
git diff / PR / migration
        ↓
ctxspan impact  (CLI + core)
        ↓
MCP impact / context  (agent)
        ↓
PR comment + report + visualization
        ↓
verified route / table / column / env / topic
```

Everything else — Go, cross-repo, field-level, OpenAPI — are **amplifiers of this vertical slice**, not a replacement.

---

## 2. What already exists (the base we build on)

| Area | Fact |
|---|---|
| Languages/stacks | Rust/Axum, TS/JS, React, Redux, Express, NestJS, Fastify, Next.js, GraphQL, Apollo, PostgreSQL, Prisma, TypeORM, Sequelize, MongoDB/mongoose, ClickHouse, Kafka, RabbitMQ, env |
| CLI | `setup`, `upgrade`, `init`, `index`, `watch`, `visualize`, `find`, `shared`, `boundaries`, `callers`, `callees`, `references`, `stats`, `coverage`, `neighbors`, `blast-radius`, `env-usage`, `route-to-data`, `span`, `serve`, `check` |
| MCP | `find`, `shared`, `boundaries`, `callers`, `callees`, `references`, `neighbors`, `blast_radius`, `env_usage`, `route_to_data`, `stats`, `coverage` |
| Response | JSON, limit 50 by default, `partial`, `omitted_by_limit`, `unlinked` / `unlinked_kind`, `next_step`, `stale`, `confidence`, `provenance` |
| Storage | SQLite `.ctxspan/graph.db` + petgraph in memory; incremental index by BLAKE3 |
| Freshness | `watch`, `stale` after an hour, petgraph reload without restarting serve |
| Human | `ctxspan visualize`: neighborhood, cycles, hubs, route → data, coverage, boundaries, blast, callers, module path |
| Dogfood | ctxspan: 214 files, 3220 nodes / 6759 edges, coverage 6; dmp-backend: 1684 files, 7788 / 21406, coverage 21 (all — `this._model`) |

**Strengths that must not be lost:** locality and privacy, one binary, fast traversals, honest `partial`/`unlinked`, no "safe" in the wording.

---

## 3. Where exactly value is lost (with evidence)

| # | Gap | Evidence | What this means for the product |
|---|--------|----------------|-----------------------------|
| 1 | Everything starts from a symbol name | `find`, `callers`, `blast_radius`; `span` works only with anchors in the text; there is no `get_context` | The agent in a PR knows the files but not the node id. An entry point "change → nodes" is needed. |
| 2 | No workflow | No PR/CI/pre-commit command; `check` is only a golden check for the maintainer | Value does not reach the reviewer and the team lead. |
| 3 | Noise and blind spots | On dmp-backend test `CALLS` and `this._model`; field-level is postponed; `route_to_data` may be `no_data` | The user stops trusting the answer after 2–3 false positives. |
| 4 | Installation only for OpenCode | `setup.rs` writes the OpenCode plugin + MCP; Cursor/Claude/VS Code are manual | Most of the AI agent market does not see the product. |
| 5 | The system ends at the repo boundary | `shared` only matches ids, there are no edges; the OpenAPI client is not linked | Microservices and monorepos with generated clients — the main case for a system graph — are not covered. |

---

## 4. Product bet and metrics

### 4.1. Positioning

**ctxspan is an impact layer for AI agents and reviewers: what a change in code, schema, config or a queue will affect — before it lands in main.**

Not "another code graph" and not "a Cursor replacement". Local, private, system-wide, honestly incomplete.

### 4.2. North Star (proxy, no network telemetry)

> The share of changes (PRs / commits / migrations) for which `impact` returned **at least one concrete target** — a route, table/column, env or topic — and that target was opened or mentioned in review.

For a local tool we measure on the beta cohort and in CI logs. Later — an opt-in local JSONL (see P-17 in the parking lot), without sending anything to a server.

### 4.3. Leading metrics

| Metric | First-wave goal | How to measure |
|---|---|---|
| Time-to-first-impact (TTFI) | < 5 minutes from download to the first `impact` | manual run on 3 clean machines |
| Share of changed files that have ≥1 node | ≥ 80% | `impact --format json`: `summary.files_matched / summary.files` |
| Share of impact responses with ≥1 linked target | ≥ 60% on curated repos | golden + manual labeling of 50 changes |
| Precision of impact targets | ≥ 80% | curated set of 50 changes, 2 reviewers |
| False "safe" | 0 | grep over responses and docs |
| p95 `impact` | < 500 ms on 10k nodes | benchmark on fixtures + OSS |
| Supported hosts | ≥ 3 (Cursor, Claude Code, VS Code) | `setup --host` + `doctor` |
| Duplicate PR comments | 0 | e2e action on a test PR |

### 4.4. Guardrails

- Never write "safe", "complete list", "not used".
- Do not send code, paths or names to a server by default.
- Do not store env values or secrets.
- Do not break JSON: additive fields only; old clients must not fail.
- Do not replace existing tools; new ones go alongside.
- Do not pull in embeddings / HTTP MCP / tsc / Neo4j without a separate decision.

---

## 5. Change map

Priorities: **P0** — do now, **P1** — next wave, **P2** — after value is confirmed, **P3** — parking lot / on request.

| ID | Change | Result for the user | Wave | Priority | Estimate | Depends on |
|----|-----------|----------------------------|-------|-----------|--------|---------|
| **P-01** | `ctxspan impact`: diff/files → affected nodes | "What will my diff affect?" in one answer | 1 | **P0** | 3–5 d | — |
| **P-02** | MCP `impact` + `context` | The agent gets impact and context without CLI acrobatics | 1 | **P0** | 2–3 d | P-01 |
| **P-03** | `setup` for Cursor/Claude/VS Code + `doctor` | 5 minutes to the first answer in any harness | 1 | **P0** | 3–5 d | — |
| **P-04** | Demo + quickstart | The user sees the value before reading docs | 1 | **P0** | 1–2 d | P-01 (impact step) |
| **P-05** | GitHub Action: PR impact comment | Impact reaches the reviewer by itself | 2 | **P0** | 3–5 d | P-01; P-06 for `fail-on` |
| **P-06** | Impact quality: severity, tests, `--fail-on` | Not 50 nodes, but "what to check first" | 2 | **P1** | 2–4 d | P-01 |
| **P-07** | `explain` + unknowns/evidence | Clear why the graph thinks so and what it does not see | 2 | **P1** | 2–3 d | — |
| **P-08** | Visualize: change overlay + path + callers | The reviewer sees a picture, not JSON | 2 | **P1** | 4–6 d | P-01 |
| **P-09** | Workspace / cross-repo links | Impact travels from service A to service B | 3 | **P1** | 5–8 d | P-01 |
| **P-10** | Field/column-level impact (Prisma → TypeORM/Sequelize) | "I'm changing `users.email`" gets a precise answer | 3 | **P1** | 4–8 d | P-01 |
| **P-11** | `this._model` / inherited CRUD (spike + gate) | 21 collections and 37 routes stop being blind | 3 | **P2** | 3–5 d spike | P-01 |
| **P-12** | Go extractor | Go services in the graph | 4 | **P2** | 8–12 d | P-01 |
| **P-13** | Parallel index + progress + timings | Large repos are indexed predictably | 4 | **P2** | 5–8 d | — |
| **P-14** | Distribution: Homebrew/Scoop/curl/Docker | Installation without manual downloads | 4 | **P2** | 3–5 d | — |
| **P-15** | OpenAPI client ↔ server | Full-stack impact does not break at HTTP | 4 | **P2** | 5–8 d | P-01 |
| **P-16** | Extractor registry / config | A new extractor without CLI changes | 4 | **P2** | 2–3 d | — |
| **P-17** | Opt-in local usage log | You can see what is actually used | parking | P3 | 1–2 d | — |

**If you can do only one thing — P-01. If two — P-01 + P-03. If three — P-01 + P-03 + P-05.**

---

## 6. Details

Template for each item: problem → result → scope → how to do it → acceptance → tests → out of scope → risks. Subtasks can be filed as separate issues, keeping the ID.

---

### P-01. `ctxspan impact`: change → affected nodes

**Wave:** 1 · **Priority:** P0 · **Estimate:** 3–5 days · **Depends on:** —
**Status:** `done (2026-12-04)` — 3 reviews, final PASS; 551 workspace tests, 18 impact E2E, 117 core.
**Architect plan:** `/tmp/opencode/plans/P-01-plan.md` (implemented; below is a short summary).

#### Problem

Currently impact is computed only from a node name (`blast-radius column:...`). In real work the starting point is a diff, a PR, a migration or a list of files. The user/agent has to guess the node id first, and that is exactly the work the product promised to remove.

#### Result

A single command:

```bash
ctxspan impact --since origin/main
ctxspan impact --files src/users.ts src/routes.ts --format markdown
git diff --name-only | ctxspan impact --stdin --format json
```

returns a **ranked** report: which route / table / column / collection / env / topic / component may be affected, with `path:line`, `via`, `confidence` and honest `unmatched_files` / `partial` / `unlinked`.

#### Scope

- Core types and traversal: `ImpactResponse`, `ImpactTarget`, `ImpactSummary`, `ImpactFile`, `ImpactUnlinked`; `schema: "ctxspan.impact.v1"`.
- **Two passes:** incoming "who depends on the changed code" + outgoing "what the changed code touches". `blast_radius` is incoming-only, so it alone is not enough.
- `GraphSession::impact(...)`, `MultiGraph::impact(...)`.
- CLI `Command::Impact` + git change providers.
- Formats `text`, `json`, `markdown`; `text` is the default, `json` is the stable contract.
- Defaults: depth 3 (max 5), limit 50 (max 500), tests excluded; `--include-tests` brings them back.
- No "safe" anywhere; `advisory` is always in the response.

#### How to do it

1. **Types.** In `crates/ctxspan-core/src/query.rs` add:

   ```rust
   pub struct ImpactQuery {
     pub files: Vec<String>,
     pub depth: usize,
     pub limit: usize,
     pub include_tests: bool,
     pub base_dir: Option<String>,   // CLI cwd / MCP root
     pub sources: Vec<String>,       // files|since|staged|working_tree|stdin
   }

   pub struct ImpactTarget {
     pub node: NodeRef,
     pub distance: usize,
     pub via: Vec<String>,          // id chain from changed to parent
     pub via_kinds: Vec<String>,    // kind of each hop
     pub relation: Option<String>,  // last edge
     pub severity: String,          // high/medium/low; critical — P-06
     pub confidence: Option<f32>,   // min along the chain
     pub direction: String,         // dependent | effect
   }

   pub struct ImpactFile {
     pub input: String,             // as it came in
     pub path: Option<String>,      // path in the graph
     pub matched_by: String,        // exact|suffix|ambiguous|test_excluded|directory|none
     pub nodes: usize,
   }

   pub struct ImpactSummary { /* files*, changed/seeds, affected, routes, gql, tables, columns,
     collections, ch_*, env, topics, queues, exchanges, components, hooks, functions, other,
     partial, omitted_by_limit */ }

   pub struct ImpactUnlinked { pub id: String, pub kind: String,
     pub reason_kind: String, pub reason: String }

   pub struct ImpactResponse {
     pub query: ImpactQuery,
     pub schema: String,            // "ctxspan.impact.v1"
     pub changed: Vec<NodeRef>,     // seed nodes
     pub affected: Vec<ImpactTarget>,
     pub files: Vec<ImpactFile>,
     pub unmatched_files: Vec<String>,
     pub excluded_test_files: Vec<String>,
     pub unlinked: Vec<ImpactUnlinked>,
     pub summary: ImpactSummary,
     pub advisory: String,
     pub next_step: Option<String>,
   }
   ```

2. **Paths.** Normalize the input: `\` → `/`, `./`, `//`, `..`; candidates are graph-relative, relative to `base_dir` and `root`; exact match via `GraphStore::nodes_with_paths`, then suffix fallback with `matched_by: exact|suffix|ambiguous`. Files without nodes go to `unmatched_files`, never silently dropped. Do not expand directories (`matched_by: directory`).

3. **Seed nodes.** Leaves: `route`, `gql`, `table`, `column`, `collection`, `ch_*`, `env`, `topic`, `queue`, `exchange`, `component`, `hook`, `fn`, `class`, `struct`, `impl`, `trait`, `enum`. `file`/`mod` are fallback only. More than `MAX_SEEDS_PER_FILE` — truncate and set `partial`.

4. **Traversal (two passes).**
   - **A, incoming:** new `MemoryGraph::blast_radius_many(seeds, depth, kinds, limit)`; one BFS for all seeds, honest distance/omitted.
   - **B, outgoing effects:** `route`/`gql` → `HANDLES`/`RESOLVES` + data to depth ≤2; `fn`/`class` → `READS`/`WRITES`/`PUBLISHES`/`CONSUMES` at 1; `component`/`hook` → `CALLS` only into `route`/`gql`.
   - Terminal kinds (`table`, `column`, `collection`, `ch_*`, `env`, `topic`, `queue`, `exchange`) are not expanded, otherwise a column impact would pull in all its writers.
   - Merge by `id`: minimum distance, `dependent` on ties, max confidence, restore `via`. Multi-graph — dedupe by `(root, id)`.

5. **Test filter.** Extend the existing `is_test_source_path` (`memory.rs`) into a public helper in core (for example, `crates/ctxspan-core/src/test_paths.rs` or `query.rs`), use it in impact. The patterns already exist: `tests/`, `/tests/`, `__tests__`, `__mocks__`, `.spec.`, `.test.`. Do not change the default `blast_radius` behavior.

6. **Ranking.** distance ↑, then kind priority: `route`/`gql` → `table`/`column`/`collection`/`ch_table` → `env`/`topic`/`queue`/`exchange` → `component`/`hook` → `fn`/`class`/`mod`. Within a kind — confidence ↓, then path/name for determinism.

7. **CLI providers.** New `crates/ctxspan/src/impact.rs` (or `git.rs`):
   - `--files a,b,c` / repeatable;
   - `--since <ref>` → `git diff --name-only -z --diff-filter=ACMRD <ref>...HEAD`;
   - `--staged` → `git diff --cached --name-only -z --diff-filter=ACMRD`;
   - `--working-tree` → `git diff HEAD --name-only -z --diff-filter=ACMRD` + untracked (`git ls-files --others --exclude-standard -z`); this is "everything not in a commit";
   - `--stdin` → one per line (`\n`/`\r\n`, skip empty and `#…`);
   - merge several sources, dedupe preserving order.
   Always `-z` (non-ASCII paths); a git error — a clear message, not a panic; no source — `bail!`.

8. **Formats.** `json` — `serde_json` response; `markdown` — title, summary, "what to check" table, `unmatched_files`, `unlinked`, `advisory`; `text` — compact for the terminal. Do not write "safe" in markdown.

9. **Documentation.** README (CLI table + quick start), `PROJECT_OVERVIEW §5.9`, `STATUS` (Last session + Dogfooding), `GOLDEN_GRAPH` if a golden is added.

#### Acceptance criteria

- [ ] On the fixture `POST /api/users` → handler → `WRITES column:public.users.user_id`: `impact --files src/users.ts` returns `route:POST /api/users`, `table:public.users`, `column:public.users.user_id` (email is not written in this fixture — see plan §10-A).
- [ ] `--format json` is valid and contains `query`, `schema`, `changed`, `affected`, `files`, `summary`, `unmatched_files`, `unlinked`, `advisory`; the fields are additive.
- [ ] `--format markdown` contains a summary, a table and "what to check"; no "safe" anywhere.
- [ ] A file without nodes goes to `unmatched_files` and is not ignored.
- [ ] `--include-tests` is `false` by default: `.spec.`/`.test.` nodes are excluded; with the flag they are included.
- [ ] `--limit 1` yields `omitted_by_limit > 0` and `partial: true`.
- [ ] `--working-tree` in a temp git repo finds an edit and an untracked file; `--staged` after `git add`; `--since HEAD~1` after a second commit.
- [ ] `--depth 6` / `--limit 0` / no source — a clear error, exit 1.
- [ ] `cargo fmt --all` and `cargo test --workspace` — exit 0; golden v0.1–v0.9 are not broken.
- [ ] If dmp-backend is available: `impact --files` yields ≥1 route/collection on 3 different files; the numbers are recorded in STATUS.

#### Tests

- Unit in `ctxspan-core`: impact on an in-memory graph (route → fn → column), dedupe, ranking, test filter, `unmatched_files`.
- E2E `crates/ctxspan/tests/impact.rs`: fixture + CLI + git temp repo.
- Golden `fixtures/golden/v0.10-impact.json` + fixture `fixtures/v0.10-impact/`.
- Regression `regression.rs` / existing goldens.

#### Out of scope

- PR comment (P-05), severity/fail-on (P-06), cross-repo (P-09), field-level (P-10).
- Automatic code fixes.
- LLM explanation.

#### Risks and mitigation

| Risk | Mitigation |
|---|---|
| Absolute paths vs repo-relative | normalization + `unmatched_files` + a test for Windows separators |
| Deleted files | index HEAD before impact; `unmatched_files` in the response; document |
| Fanout explosion on a large file | seed leaves only; `--limit`; `partial`; `--depth` |
| False "nothing affected" | `unlinked` for a seed without data edges; `advisory`; `next_step` |
| Determinism | sort by (distance, kind priority, confidence, id) |

---

### P-02. MCP `impact` + `context`

**Wave:** 1 · **Priority:** P0 · **Estimate:** 2–3 days · **Depends on:** P-01
**Status:** `done (2026-12-05)` — review PASS (`/tmp/opencode/reviews/P-02-review.md`); 14 tools, serve E2E 10, workspace 586.

#### Problem

An agent in Cursor/Claude Code should not assemble node ids by hand. Low-level tools (`find` → `callers` → `blast_radius`) require 3–4 calls and an understanding of the graph. There is no high-level "here is the diff — what is affected". `span` exists only as an OpenCode CLI plugin.

#### Result

Two MCP tools:

- `impact(paths: [string], depth?, limit?, include_tests?, root?)` — the same as the CLI, but without git; the agent passes files from `git diff`.
- `context(text: string, budget?, root?)` — a wrapper over `MultiGraph::span`: anchors → package; if empty — a structured `not_found` with `anchors` and `next_step`, not an empty string.

#### Scope

- `crates/ctxspan-mcp/src/server.rs`: `#[tool]` methods, `Parameters` structs, descriptions.
- Tool `impact` calls `MultiGraph::impact`; `context` — `MultiGraph::span`.
- Update `#[tool_handler(instructions = ...)]`: "for a PR first `git diff --name-only`, then `impact`".
- README: MCP tools table.
- Do not add HTTP MCP, prompts/resources in this item (they can be done later).

#### How to do it

1. `ImpactParams { paths: Vec<String>, depth: Option<usize>, limit: Option<usize>, include_tests: Option<bool>, root: Option<String> }`.
2. `ContextParams { text: String, budget: Option<usize>, root: Option<String> }`.
3. Validate depth/budget like the existing tools; errors — `Err(String)`.
4. `impact` returns `graphs.answer_json(...)`; `context`: `Some(package)` → JSON, `None` → `{"status":"not_found","anchors":[...],"next_step":"..."}`.
5. JSON-RPC `serve` tests in `crates/ctxspan/tests/` (following the existing MCP tests): tool listed, impact returns route, an empty context has `next_step`.
6. Update `README.md` (12 → 14 tools) and `docs/CONFIG.md` if the list is there.

#### Acceptance criteria

- [ ] MCP `impact` is visible in `tools/list`; a call on the fixture returns `route`/`table`.
- [ ] MCP `context` on text with `POST /api/users` returns a package; on meaningless text — `status: not_found` + `next_step`.
- [ ] Responses are bounded by `DEFAULT_LIMIT` / `budget`; `partial`/`omitted` are present.
- [ ] No code snippets; only path/line/id.
- [ ] E2E `serve_impact_*` and `serve_context_*` are green; `cargo test --workspace` exit 0.
- [ ] README/MCP instructions updated.

#### Out of scope

- MCP prompts/resources (N-9) — a separate decision.
- HTTP MCP.
- Automatic `git` inside MCP: the agent passes paths.

#### Risks

| Risk | Mitigation |
|---|---|
| The agent passes absolute paths | normalization in core; `unmatched_files` |
| JSON too large | limit/budget; `partial`; tool description |
| Overlap with `blast_radius` | `impact` is about a change set; `blast_radius` stays about a single node |

---

### P-03. `setup` for Cursor / Claude Code / VS Code + `doctor`

**Wave:** 1 · **Priority:** P0 · **Estimate:** 3–5 days · **Depends on:** —
**Status:** `done (2026-12-05)` — 2 reviews, final PASS (`P-03-review-2.md`); mode 0600, merge of `cwd`/`env`; setup 18 + doctor 7 tests.

#### Problem

`crates/ctxspan/src/setup.rs` installs the binary, the OpenCode plugin and MCP only into OpenCode. A Cursor/Claude Code/VS Code user has to write JSON manually, find the absolute path and restart the IDE. Installation errors are diagnosed by eye only.

#### Result

```bash
ctxspan setup --host cursor
ctxspan setup --host all --dry-run
ctxspan doctor
ctxspan doctor --json
```

`setup` idempotently adds the MCP server to the config of the chosen host without breaking other keys. `doctor` explains what is broken and what to do.

#### Scope

- Refactor `setup.rs`: `Host` + `HostConfig` (path, format Json/Jsonc/Toml, key path, write strategy).
- Hosts: `opencode` (current), `cursor` (`~/.cursor/mcp.json` / `.cursor/mcp.json`), `claude` (project `.mcp.json`; global — per the current documentation), `vscode` (`.vscode/mcp.json`), `windsurf` (`~/.codeium/windsurf/mcp_config.json`), optionally `codex`.
- `--dry-run`, `--force`, `--project` (for project configs).
- `doctor` — checks and an exit code.
- Tests with temp HOME and env-override (like the current `CTXSPAN_SETUP_*`).

#### How to do it

1. Move the current OpenCode logic into `setup/opencode.rs`; a shared `setup/mod.rs`.
2. Describe `HostConfig`:

   ```rust
   enum ConfigFormat { Json, Jsonc, Toml }
   struct HostConfig {
     name: &'static str,
     global_path: Option<PathBuf>,
     project_path: Option<PathBuf>,
     format: ConfigFormat,
     key_path: &'static [&'static str], // ["mcpServers","ctxspan"] or ["mcp","servers","ctxspan"]
   }
   ```

3. For each host — **check the official documentation as of the task date**. If the format is not confirmed — do not write it; print a snippet and `manual: true`. Do not guess.
4. JSONC: reuse/extract a careful OpenCode editor; preserve comments. For plain JSON — `serde_json::Value`, insert only its own key.
5. `setup` prints: binary, PATH, host(s), file, "restart IDE", `ctxspan index`.
6. `doctor`:
   - binary version and path;
   - `~/.ctxspan/ctxspan.yaml`, repo `.ctxspan/`, `graph.db`;
   - `stats` (nodes/edges/indexed_at/age);
   - `coverage` summary;
   - MCP entries per host (present/absent/broken JSON);
   - `CTXSPAN_*` env;
   - result: `ok`, `warn`, `error`; `next:` commands.
   - `--json` — a stable schema.
7. Exit code: `0` — all good; `1` — no graph/broken config; `2` — warnings (stale, holes) — decide and record in docs.
8. Docs: `CONFIG.md` host matrix; README install.

#### Acceptance criteria

- [ ] `setup --host cursor` on a temp HOME creates `~/.cursor/mcp.json` with `ctxspan` and an absolute path; a repeated run does not duplicate.
- [ ] `setup --host all --dry-run` writes no files and prints the plan.
- [ ] `setup` does not remove other keys and does not break OpenCode JSONC comments.
- [ ] `doctor` on a repo without `.ctxspan` says `ctxspan index` and returns 1.
- [ ] `doctor` on an indexed repo shows nodes/edges/age/coverage and `ok`.
- [ ] `doctor --json` is valid and additive.
- [ ] Tests with temp HOME; no network calls.
- [ ] README/CONFIG updated.

#### Out of scope

- Automatic IDE installation.
- Installation telemetry.
- Windows GUI dialogs.

#### Risks

| Risk | Mitigation |
|---|---|
| Host formats change | check the docs; `manual` fallback; do not guess |
| JSONC comments | do not rewrite the whole file without a parser; test |
| Permissions on global configs | a clear error + snippet |

---

### P-04. Demo + quickstart

**Wave:** 1 · **Priority:** P0 · **Estimate:** 1–2 days · **Depends on:** P-01 (impact step)
**Status:** `done (2026-12-05)` — review PASS (`P-04-review.md`); demo 2 E2E, demo.sh + QUICKSTART.

#### Problem

A person downloaded the binary and ran `setup`, but does not know what to ask. The README is long, fixtures are scattered, and the value is visible only after studying the documentation. There is no "wow" in 2 minutes.

#### Result

```bash
git clone …
cd ctxspan
./scripts/demo.sh
```

The script runs on a copy of the fixture: `init` → `index` → `route-to-data` → `blast-radius` → `impact` → `coverage`, and prints a short walkthrough. The README starts with 3 commands and one real answer.

#### Scope

- `scripts/demo.sh` (bash, no network) on `fixtures/fullstack-slice` + `fixtures/data-slice`.
- `docs/QUICKSTART.md` — 5 minutes, 4 commands, expected output.
- README: a top block "Try it in 2 minutes" + a link.
- Do not add a new fixture if the existing ones are enough.

#### How to do it

1. The script creates a temp dir, copies the fixture (does not write `.ctxspan` into the repo), `ctxspan init`, `ctxspan index`.
2. Runs:
   - `route-to-data "POST /api/users"`;
   - `blast-radius column:public.users.user_id`;
   - `impact --files src/users.ts --format markdown`;
   - `coverage`.
3. Prints headings and the expected meaning (2–3 lines), not "safe".
4. Checks the exit code; `set -euo pipefail`.
5. `QUICKSTART.md`: installation, `setup`, `index`, 4 questions, what to do next.
6. README: 3 commands + the expected JSON fragment.

#### Acceptance criteria

- [ ] `bash scripts/demo.sh` on a clean checkout exits 0 and prints route/column/impact.
- [ ] The script leaves no `.ctxspan` in the repo and requires no network.
- [ ] `QUICKSTART.md` is verified on a person/agent: the 4 commands work.
- [ ] The README top block is no longer than a screen.

#### Out of scope

- Video/GIF (can be done later).
- Public demo hosting.

---

### P-05. GitHub Action: PR impact comment

**Wave:** 2 · **Priority:** P0 · **Estimate:** 3–5 days · **Depends on:** P-01
**Status:** `done (2026-12-05)` — review PASS (`P-05-review.md`) + fixes; `action.yml`, `scripts/action/*`, `docs/CI.md`, `release.yml` SHA256SUMS; 77 unit + 39 e2e dry-run. An external check remains: a real GitHub PR (live `gh`, macOS/Windows) — unavailable in this environment.

#### Problem

Impact lives in the terminal/chat. The reviewer does not see it. Every PR is a natural point where ctxspan's value can be shown to the team without installation.

#### Result

A composite Action:

```yaml
- uses: your-org/ctxspan/action@v1
  with:
    base: ${{ github.event.pull_request.base.sha }}
    comment: "true"
    fail-on: ""
```

The Action indexes the repo, takes the diff, runs `ctxspan impact --format markdown`, writes the job summary and **updates a single** comment with the `<!-- ctxspan-impact -->` marker.

#### Scope

- `action/action.yml`, `action/impact.sh`.
- Download of the release binary per OS/arch (Linux/macOS/Windows) + checksum.
- `ctxspan index` (force or incremental), diff, impact.
- `$GITHUB_STEP_SUMMARY` always; PR comment — if a token exists and `comment=true`.
- `fail-on` (after P-06) — exit **3** (0 report, 1 error, 2 CLI error).
- Example workflow in `docs/examples/`.
- No secrets in the logs.

#### How to do it

1. `action.yml`:

   ```yaml
   name: ctxspan impact
   inputs:
     base: { default: "${{ github.event.pull_request.base.sha }}" }
     version: { default: "latest" }
     comment: { default: "true" }
     fail-on: { default: "" }
     depth: { default: "3" }
   runs:
     using: composite
     steps:
       - shell: bash
         run: bash "${{ github.action_path }}/impact.sh"
   ```

2. `impact.sh`:
   - determine `uname`/arch, download the asset, `chmod +x`;
   - `ctxspan index` (create `.ctxspan` if it is missing);
   - `git fetch --no-tags --depth=1 origin "$BASE"` if needed;
   - `FILES=$(git diff --name-only "$BASE"...HEAD)`; empty → summary "no changes", exit 0;
   - `ctxspan impact --files ... --format markdown --depth "$DEPTH"` → `impact.md`;
   - `cat impact.md >> "$GITHUB_STEP_SUMMARY"`;
   - `comment=true`: `gh pr comment` with `--body-file`; if a comment with the marker already exists — find it via `gh api` and `PATCH` (idempotent);
   - `fail-on`: pass it through to `impact` (P-06) and return the code.
3. Permissions: `pull-requests: write`, `contents: read`. On a fork PR a comment may be unavailable — fall back to the summary, without failing.
4. Tests: `bash -n`, `shellcheck` (if available), local `CTXSPAN_ACTION_DRY_RUN=1`; e2e on a test PR — manually, recorded in STATUS.
5. Docs: `docs/CI.md` or a README section; example workflow.

#### Acceptance criteria

- [ ] The Action on a test PR writes a summary and one comment; a repeated run updates it instead of duplicating.
- [ ] Empty diff → "no changes", exit 0.
- [ ] `comment=false` → summary only.
- [ ] `fail-on` returns 3 and fails the job only at the given level (after P-06).
- [ ] No token/permissions → a clear warning, the summary still exists.
- [ ] Linux runner is the primary one; macOS/Windows — graceful.
- [ ] Docs with an example.

#### Out of scope

- A dedicated GitHub App.
- Comments in GitLab/Bitbucket (separately, on request).
- Automatic merge/review.

#### Risks

| Risk | Mitigation |
|---|---|
| A large repo indexes longer than the limit | cache `.ctxspan` keyed by commit; timeout; `--depth`; summary with a warning |
| Fork PR without permissions | summary fallback |
| Duplicate comments | marker + update |
| Downloading the release | checksum; pinned version; no `cargo install` fallback needed |

---

### P-06. Impact quality: severity, tests, `--fail-on`

**Wave:** 2 · **Priority:** P1 · **Estimate:** 2–4 days · **Depends on:** P-01
**Status:** `done (2026-12-05)` — 2 reviews, final PASS (`P-06-review-2.md`); severity/checklist/confidence, `--fail-on` exit 3, traversal cap independent of `--limit`.
**Difference from the sketch:** `critical` — only API/data/infra no farther than 2 incoming hops or 1 write effect; read effects, confidence < 0.8, import-only and tests lower the severity. `--format github` was not done (an "optional" option).

#### Problem

A raw subgraph is 20–50 nodes. The reviewer needs "what to check first", and CI needs "when to fail". Test files and low confidence drown the signal.

#### Result

`impact` returns `severity` and `checklist`; `--fail-on` provides a CI gate; `--include-tests` controls noise; the summary has `min_confidence` and `low_confidence_edges`.

#### Scope

- `ImpactSeverity` + rules.
- `--fail-on critical|high|route|table|env|topic` (can be combined).
- `--format github` — optional, annotations.
- `confidence` summary.
- Do not change the default `blast_radius`.

#### How to do it

1. Severity:
   - `critical`: `route`/`gql`/`table`/`column`/`collection`/`ch_table`/`env`/`topic`/`queue`/`exchange` at distance ≤ 2;
   - `high`: the same at distance 3, or `component`/`hook` ≤ 2;
   - `medium`: `fn`/`class`/`mod`/`file`;
   - `low`: test/import-only only.
2. `checklist`: top-10 by severity with `path:line` and `via`; the format is one line per target.
3. `--fail-on`: a parser; **exit 3** if there is a target ≥ the threshold/the specified kind; text in stderr; JSON is still printed.
4. Test filter: `is_test_source_path` + `include_tests`; on `impact` default false.
5. Confidence: `min_confidence`, `median_confidence`, `low_confidence_edges` (<0.8) in the summary.
6. Tests: a fixture with route at distance 1/3; `--fail-on` exit code; test filter.
7. Docs: README, CI guide.

#### Acceptance criteria

- [ ] On the fixture, a route at distance 1 → `critical`; a route at distance 3 → `high`.
- [ ] `--fail-on route` → exit 3; without a route → 0.
- [ ] `.spec.` files are excluded by default; `--include-tests` includes them.
- [ ] `summary.low_confidence_edges` is correct on the fixture.
- [ ] `cargo test --workspace` exit 0; JSON additive.

#### Out of scope

- ML ranking.
- User-defined severity rules (can be later via config).

---

### P-07. `explain` + unknowns/evidence

**Wave:** 2 · **Priority:** P1 · **Estimate:** 2–3 days · **Depends on:** —
**Status:** `done (2026-12-05)` — 2 reviews, final PASS (`P-07-review-2.md`); CLI + MCP tool #15, `why` for 17 kinds, limitations from EXTRACTORS.

#### Problem

`provenance` is on the edges, but there is no single answer to "why does the graph think A is linked to B, and what does it not see". The user cannot tell "there is no link" from "the extractor does not handle this pattern". This is the main trust barrier.

#### Result

```bash
ctxspan explain saveUser
ctxspan explain column:public.users.email --json
```

The response: the node, incoming/outgoing edges with `extractor`, `confidence`, `path:line`, `why`, `unlinked`, `next_step` and a list of known blind spots for the participating extractors. MCP `explain` — the same JSON.

#### Scope

- `crates/ctxspan-core/src/explain.rs` (or `query.rs`): `ExplainResponse`, `ExtractorNote`.
- A static table of limitations per extractor (rust-core, typescript-core, pg-queries, http-client, mongo, graphql, env, prisma/typeorm/sequelize).
- CLI `Command::Explain { name, json }`.
- MCP tool `explain` (add in P-02 or separately).
- No snippets by default (OQ-13).

#### How to do it

1. `ExplainResponse { symbol: SymbolResponse, node: NodeRef, incoming: Vec<EdgeRef>, outgoing: Vec<EdgeRef>, extractors: Vec<ExtractorNote>, unlinked: Option<String>, next_step: Option<String> }`.
2. `ExtractorNote { name, edges, limitations: Vec<String> }`; limitations — a static list, not guesses.
3. Resolution like `references`; ambiguous → candidates + next_step.
4. CLI: human-readable by default, `--json` — stable.
5. MCP: tool `explain(name, root?)`; description "why the graph links this and what it may miss".
6. Tests: a fixture with CALLS and provenance; a node without edges → `no_edges` + limitations; no secrets.
7. Docs: README MCP/CLI, `GAPS.md` link.

#### Acceptance criteria

- [ ] `explain saveUser` shows incoming/outgoing edges with extractor/path/line.
- [ ] For `column:...` without READS/WRITES — `unlinked` + pg/ORM limitations.
- [ ] `--json` is valid; no snippets.
- [ ] MCP `explain` returns the same contract.
- [ ] No "safe"/"complete list" anywhere.

#### Out of scope

- Reading sources and generating LLM explanations.
- `verify_edge` with file re-reading.

---

### P-08. Visualize: change overlay + path + callers

**Wave:** 2 · **Priority:** P1 · **Estimate:** 4–6 days · **Depends on:** P-01
**Status:** `done (2026-12-05)` — review PASS (`P-08-review.md`) + 2 rounds of fixes; the browser gate was passed by the orchestrator in a real Chromium: impact/targets/filters/path `out|in|both`/combined/reload, 0 console errors. 16 visualize E2E.

#### Problem

The `ctxspan visualize` page is a graph debugging tool, not a review tool. It shows a neighborhood, but not "here are my changed files and what they affect". [VISUALIZE.md](VISUALIZE.md) already has a recommended list; this item covers the most valuable parts.

#### Result

```bash
ctxspan visualize --since origin/main
```

The page opens with the changed nodes highlighted and a "what the change will affect" panel; you can build a path A→B and see the full list of callers.

#### Scope

- `GET /api/impact?files=` (P-01).
- `GET /api/path?from=&to=&kinds=` — the shortest path.
- `GET /api/callers?id=` — all incoming CALLS, not only on the canvas.
- UI: change panel, highlighting, legend, a "path" button.
- `visualize --since <ref>` / `--files` — the starting set.
- HTTP tests on a temp graph.

#### How to do it

1. `crates/ctxspan/src/visualize.rs`: add routes; query parsing; core calls.
2. `crates/ctxspan-core/src/memory.rs`: `shortest_path(from, to, kinds)` (BFS with predecessors) or reuse `module_path` for `mod`; for general nodes — a new method.
3. UI `crates/ctxspan/assets/visualize.html`: a panel with files, ring style for `changed`, impact list by severity; path input; callers list.
4. `--since` / `--files` in the CLI `Visualize`; pass them into the HTML as the initial state.
5. Tests: `/api/impact`, `/api/path`, `/api/callers` on the fixture; UI — a manual run, recorded in STATUS.
6. Docs: `VISUALIZE.md` slice 3; README.

#### Acceptance criteria

- [ ] `visualize --since HEAD` highlights the nodes of the changed file and shows the impact panel.
- [ ] `/api/path` returns a chain of nodes and edges; an empty path — `status: not_found`.
- [ ] `/api/callers` returns the full list, not only the canvas.
- [ ] No "safe" anywhere; an empty response comes with a caveat.
- [ ] HTTP tests are green; the manual run is recorded.

#### Out of scope

- A canvas of the whole repository.
- Merging several `graph.db`.
- HTTP MCP.

---

### P-09. Workspace / cross-repo links

**Wave:** 3 · **Priority:** P1 · **Estimate:** 5–8 days · **Depends on:** P-01
**Status:** `done (2026-12-05)` — 3 reviews, final PASS (`P-09-review-3.md`); `ctxspan.workspace.yaml` + `.ctxspan/workspace.json`, matching of topic/env/http/data/package with confidence, `http_call` for unresolved client calls, cross-BFS with roles/cycles/caps, stale + auto-refresh, CLI `workspace` and `impact --workspace`, MCP workspace params; 15 workspace E2E.

#### Problem

Microservices: a producer in repo A, a consumer in repo B. `shared` shows a matching topic/route/env, but **does not create edges**; `impact` stops at the repository boundary. This breaks the main promise of a system graph.

#### Result

```bash
ctxspan workspace links --json
ctxspan impact --workspace ctxspan.workspace.yaml --since origin/main
```

Impact over topic/queue/route/env moves into another repository, marks `cross_repo: true` and `root`, but the databases are not merged.

#### Scope

- `ctxspan.workspace.yaml` (version 1): `repos: [{name, root, config?}]`, `links?`, `ignore?`.
- `ctxspan workspace links`: automatic matching of `topic:`, `queue:`, `exchange:`, `env:`; `route:` — explicit only (the `/health` risk). Extend the existing `shared` (currently `topic`/`route`/`env`) to `queue`/`exchange` or extract a shared helper.
- Generic env (`PORT`, `NODE_ENV`, `LOG_LEVEL`, `HOST`) and generic route (`/`, `/health`, `/metrics`) — ignored by default; can be overridden in `links`.
- `MultiGraph` already supports several `--config`; extend `impact` with virtual cross-links under `--workspace`.
- `workspace stats` / `doctor` — optional.
- No DB merge and no id prefixes.

#### How to do it

1. A YAML parser in `ctxspan-config` (or `ctxspan-core`), path validation.
2. `workspace links`: for each id from the `shared` set collect `CrossLink { kind, id, from_root, to_root, sites }`; sort; `matched`.
3. `impact`: after the local traversal, if a node has a cross-link, add the remote node and continue the traversal in its graph; bound depth/limit; `root` on the nodes; `cross_repo: true`.
4. Tests: two fixture repos (Kafka publish / subscribe), `links` matched; `impact --workspace` reaches the consumer; without a workspace it does not.
5. Docs: `CONFIG.md`, README, `GAPS §5`.

#### Acceptance criteria

- [ ] `workspace links` on two fixture repos returns `topic:user.created` matched.
- [ ] `impact --workspace` on the producer reaches the consumer, `cross_repo: true`.
- [ ] Without `--workspace` the behavior does not change.
- [ ] `route:` is not linked automatically without `links`.
- [ ] Databases are not merged, ids are not prefixed; tests.
- [ ] Performance: 2 graphs × 10k nodes — < 2 s.

#### Out of scope

- A single "org graph" server.
- Automatic DB merging.
- GitLab/Bitbucket.

#### Risks

| Risk | Mitigation |
|---|---|
| False matches on generic ids | auto only topic/queue/exchange/env; route — explicit; ignore `PORT`/`NODE_ENV`/`/health` |
| Cross-repo traversal explosion | depth/limit; `partial`; `cross_repo` separately |
| Different schema versions | version in the workspace yaml; an error with a hint |

---

### P-10. Field/column-level impact (Prisma → TypeORM/Sequelize)

**Wave:** 3 · **Priority:** P1 · **Estimate:** 4–8 days · **Depends on:** P-01
**Status:** `done (2026-12-05)` — 2 reviews, final PASS (`P-10-review-2.md`); Prisma+TypeORM column edges, `@map`/`@@map`, 6 negative cases; Sequelize — follow-up.

#### Problem

Currently the Prisma client gives `READS`/`WRITES` on `table:` (NODE_IDS § Prisma), although the schema already creates `column:`. TypeORM/Sequelize are similar. The question "I'm changing `users.email`" is answered with a table, not a field. For migrations this is too coarse.

#### Result

`ctxspan impact --files src/user.ts` and `blast_radius column:public.users.email` return the functions that actually read/write the field; `route_to_data` reaches the column.

#### Scope

- Prisma: `select`, `where`, `orderBy`, `data`, `update`, `create` — field names → `column:`.
- Take `@map` / `@@map` into account; relation fields are not columns.
- TypeORM: `find({ select, where })` by `@Column` names.
- Sequelize: `attributes`, `where`.
- Do not change the existing table edges; add column edges alongside.
- Fixture + golden + E2E.

#### How to do it

1. Prisma extractor: find AST object keys in the arguments of client methods; match them with the model/field; emit `READS`/`WRITES` on `column_id(schema, table, field)` with confidence 0.75–0.85.
2. TypeORM: `Repository.find({ select: { email: true }, where: { email } })` — parse the object literal; link it to the `@Column` property.
3. Sequelize: `Model.findAll({ attributes: ['email'], where: { email } })`.
4. Dynamic keys (`[field]`, spread, variables) — skip + `unlinked`/coverage note; do not invent.
5. Tests: fixture `v0.10-field`; golden; `impact` on a file with `select email` → column.
6. Docs: `EXTRACTORS.md`, `NODE_IDS.md` (if a field is added), `GAPS`.

#### Acceptance criteria

- [ ] Prisma `findMany({ select: { email: true } })` → `READS column:public.User.email` (or mapped).
- [ ] `create({ data: { email } })` → `WRITES column:...email`.
- [ ] `impact --files` on this file returns the column, not only the table.
- [ ] A dynamic key produces no false edge; coverage is marked.
- [ ] No regression of table edges and golden v0.5.
- [ ] TypeORM/Sequelize — at least one test each, if in scope.

#### Out of scope

- GraphQL fields ↔ columns (separately).
- Runtime SQL parsing.
- Full TS typing.

---

### P-11. `this._model` / inherited CRUD (spike + gate)

**Wave:** 3 · **Priority:** P2 · **Estimate:** 3–5 days spike · **Depends on:** P-01
**Status:** `done as part of P-24 (2026-12-05)` — on dmp-backend, `this._model`/`this._makeQuery` were implemented for `CrudService` subclasses, along with inherited CRUD and Mongoose fields: collections with READS/WRITES 32/53 → 39/53, holes 21 → 14, gql ok 20/140 → 84/140, routes with data 10/47 → 30/48. Full spike protocol: `/tmp/opencode/p11-spike/`; measurements: [PRODUCT_REVIEW_2026-12-05.md](PRODUCT_REVIEW_2026-12-05.md) §7.

#### Problem

On dmp-backend 27 `CrudService` subclasses pass the model to `super('Job')`, and the base methods use `this._model`. The graph sees one base method and does not link it to 21 collections; 37 of 47 routes do not reach data. This is a known blind spot (GAPS §3), postponed until the second repository.

#### Result

A spike with a decision: either per-subclass nodes for inherited methods, or an honest refusal with a recorded reason. Do not ship without a gate.

#### Scope

- Design: `fn:file#JobService.getById` + `EXTENDS`/`INHERITS` to the base; `this._model` is resolved by the receiver type in CALLS.
- Prototype on a fixture; measure graph growth, precision, coverage.
- Decision: ship / do not ship.
- If ship — ADR + tests.

#### How to do it

1. Fixture: `CrudService` with `this._model`, `JobService extends CrudService { super('Job') }`, route → `JobService.getById`.
2. Evaluate 3 options: per-subclass nodes; alias edge; nothing.
3. Metrics: +routes with data, +collections covered, graph size %, false edges.
4. Gate: ship if coverage grows ≥ 50% of blind routes and the graph grows < +10%, otherwise record the refusal.
5. Tests/ADR based on the result.

#### Acceptance criteria

- [ ] A spike document with numbers and a recommendation.
- [ ] The fixture reproduces the blind spot.
- [ ] The ship/no-ship decision is recorded in STATUS/ADR.
- [ ] If ship — `JobService.getById` → `collection:Job`, without blowing up blast radius.
- [ ] If no-ship — a clear caveat in `explain`/docs.

---

### P-12. Go extractor

**Wave:** 4 · **Priority:** P2 · **Estimate:** 8–12 days · **Depends on:** P-01
**Status:** `todo` — waiting for confirmed demand (a Go repository/user); without it we do not start.

#### Problem

Go is a major backend language; PeerDB CH-Go in v0.8 was explicitly out of scope. Without Go the product does not cover part of the microservices.

#### Result

`ctxspan index` on a Go repo gives `fn`, `struct`, `mod` (package), IMPORTS, CALLS, HTTP routes and SQL READS/WRITES; `impact` works.

#### Scope

- New crate `ctxspan-extract-go`.
- tree-sitter-go; core symbols/imports/calls.
- Routes: `net/http`, Gin, Echo, Chi (literals; groups — where possible).
- Data: `database/sql` `Query`/`Exec`/`QueryRow` string literals; `os.Getenv`.
- Fixture + golden + E2E; live OSS gate.

#### How to do it

1. `Cargo.toml`: `tree-sitter-go`; crate; workspace member; dep in the CLI.
2. Core: package/mod, fn, method, struct, imports, direct CALLS (`pkg.Fn`, `Fn`), method CALLS — by analogy with Rust/TS.
3. Routes: `.GET/.POST/...`, `http.HandleFunc`, `r.Get`; path literal only.
4. SQL: string literal → tables/columns; skip `fmt.Sprintf`.
5. Env: `os.Getenv("X")`.
6. Golden + live gate (a small Go service); precision ≥ 80% on the slice.
7. Docs: EXTRACTORS, NODE_IDS, README, STATUS.

#### Acceptance criteria

- [ ] Go fixture: `route:GET /users` + HANDLES, `READS/WRITES` on table/column.
- [ ] `impact --files main.go` returns route/table.
- [ ] `cargo test --workspace` exit 0; golden.
- [ ] Live OSS: ≥ 5 routes, ≥ 5 SQL edges, precision ≥ 80% on 20 edges.
- [ ] Dynamic paths/`fmt.Sprintf` — skip, no false edges.

#### Out of scope

- GORM/ent/sqlx generics (separately).
- gRPC/Protobuf.
- Full typing.

---

### P-13. Parallel index + progress + timings

**Wave:** 4 · **Priority:** P2 · **Estimate:** 5–8 days · **Depends on:** —
**Status:** `done (2026-12-05)` — 2 reviews, final PASS (`P-13-review-2.md`); deterministic `map_files_ordered`, 3-phase TS/Rust, single-writer `write_batch`, `--jobs/--timings/--json/--quiet/--progress`, `stats.last_index`; jobs 1/2/4/8 byte-identical; ~1.3× on 277 files (the 4–5× goal was not reached, dmp was not measured); a pre-existing incremental IMPORT drift was fixed along the way.

#### Problem

A cold index of large repos takes minutes (Langfuse 407 s in v0.8). There is no `--jobs`, no progress and no per-extractor timings. On CI this looks like a hang.

#### Result

`ctxspan index --jobs 4 --timings` speeds up a cold index and shows where the time goes. The graph is deterministic.

#### Scope

- `--jobs N` (default min(4, cores)), `--timings`, `--quiet`.
- Parallelism inside an extractor by file; extractors — sequential.
- Progress in stderr only for TTY; CI — no spam.
- A benchmark script.

#### How to do it

1. `indexer::extract` (`crates/ctxspan-core/src/indexer.rs`): split files into chunks; each thread gets its own tree-sitter parser; collect results, sort.
2. `IndexOptions { jobs, timings }`; CLI flags.
3. Progress: `files done / total`, every N; `--quiet`.
4. Timings: per extractor files/nodes/edges/ms.
5. Tests: fixtures jobs=1 vs jobs=4 — the same set of nodes/edges; no races; `cargo test`.
6. Benchmark on a large OSS repo (outside git) — record it.

#### Acceptance criteria

- [ ] `jobs=1` and `jobs=4` produce the same golden on fixtures.
- [ ] On a repo with ≥ 1000 files the speedup is ≥ 1.5x (record the configuration).
- [ ] `--timings` prints per-extractor; `--quiet` is silent.
- [ ] No data race/panic; `--jobs 1` fallback.
- [ ] Docs: README, CONFIG.

---

### P-14. Distribution: Homebrew / Scoop / curl / Docker

**Wave:** 4 · **Priority:** P2 · **Estimate:** 3–5 days · **Depends on:** —
**Status:** `done (2026-12-05)` — 2 reviews, final PASS (`P-14-review-2.md`); installer (21 offline tests), Homebrew formula, Scoop manifest, Docker 15.7 MB non-root, release/version guard, `upgrade --check` + checksum, version 0.10.0. Publishing (tag/release/tap/bucket/ghcr) — an external step, unavailable here.

#### Problem

Installation is a manual download of a file from GitHub Releases. For a dev tool this is a high barrier; `setup` helps, but the binary still has to be found.

#### Result

```bash
brew install your-org/tap/ctxspan
curl -fsSL https://.../install.sh | sh
docker run --rm -v "$PWD:/repo" ghcr.io/... ctxspan index /repo
```

#### Scope

- `install.sh` / `install.ps1` with OS/arch, checksum, `~/.local/bin`.
- Homebrew tap/formula; Scoop manifest.
- A Docker image for CI (not for MCP stdio).
- `ctxspan upgrade --check` + checksum.
- Docs.

#### Acceptance criteria

- [ ] A clean Linux/macOS installation via `install.sh` works; a checksum mismatch — fail.
- [ ] The Homebrew formula installs the binary and `ctxspan --version`.
- [ ] The Docker image indexes a fixture.
- [ ] Docs.

---

### P-15. OpenAPI client ↔ server

**Wave:** 4 · **Priority:** P2 · **Estimate:** 5–8 days · **Depends on:** P-01
**Status:** `todo` — waiting for demand; `http_call` from P-09 already covers part of the HTTP boundary.

#### Problem

A client generated from OpenAPI (orval and others) and server routes are not linked. Full-stack impact breaks at the HTTP boundary. v0.5 left a spike without a crate.

#### Result

`ctxspan index` reads OpenAPI 3 YAML/JSON, creates/links `route:` with a handler by `operationId`, and links the generated client to a route by URL+method. `route_to_data` and `impact` go through the specification.

#### Scope

- An OpenAPI 3 parser (YAML/JSON) without tsc.
- `paths` + `operationId` → `route:` + seed `fn` (unique).
- Client calls (orval `{url, method}`) → CALLS route.
- Fixture spec + generated client + server; golden.
- Do not duplicate a route if the HTTP extractor already created it.

#### Acceptance criteria

- [ ] Fixture: spec + Express route + orval client → one `route:POST /api/users`, CALLS/HANDLES.
- [ ] `impact` on the client reaches the handler and the table.
- [ ] No duplicate routes; golden; precision.
- [ ] Skip dynamic `$ref`/`ident`, do not invent.

---

### P-16. Extractor registry / config

**Wave:** 4 · **Priority:** P2 · **Estimate:** 2–3 days · **Depends on:** —
**Status:** `done (2026-12-05)` — 2 reviews, final PASS (`P-16-review-2.md`); 21 static entries, frozen order, `extractors.enable/disable/options`, `--extractors/--no-extractor`, `extractors list`, doctor check, panic isolation; golden v0.1–v0.11 unchanged.

#### Problem

The list of extractors is hardcoded in `crates/ctxspan/src/cli.rs` (`run_index`). A new crate requires a CLI change. There is no way to disable a noisy extractor. US-4.5 is not closed.

#### Result

```yaml
extractors:
  enable: [rust-core, typescript-core, ...]
  disable: [redux]
```

`ctxspan extractors list` shows the available ones; the registry is a single point.

#### Scope

- `ExtractorRegistry` with names and constructors; `run_index` uses the registry.
- Config `extractors.enable/disable`; an unknown name — an error with a hint.
- `ctxspan extractors list [--json]`.
- Do not do dynamic `.so` (Rust ABI).

#### Acceptance criteria

- [ ] Adding a built-in extractor is one registry entry, without a match in the CLI.
- [ ] `disable: [redux]` removes slice nodes; everything else without regression.
- [ ] `extractors list` shows names and provenance.
- [ ] Tests; docs CONFIG.

---

### P-17. Opt-in local usage log (parking lot)

**Wave:** parking · **Priority:** P3 · **Estimate:** 1–2 days · **Depends on:** —
**Status:** `todo` — parking lot, only on explicit request.

#### Problem

Without telemetry you cannot see which tools/commands are actually used and where people stop. But network telemetry contradicts the "local and private" positioning.

#### Result

`CTXSPAN_USAGE_LOG=1 ctxspan …` writes a local JSONL (`~/.ctxspan/usage.jsonl`) with events: command/tool, duration, result count, `status`, `partial`, `stale`, version. Without paths, names, code or env values. `ctxspan report --since 7d` prints a summary. Off by default.

#### Acceptance criteria

- [ ] By default the file is not created.
- [ ] With `CTXSPAN_USAGE_LOG=1` a JSONL appears without sensitive data.
- [ ] `ctxspan report` aggregates commands/errors/`partial` shares.
- [ ] Docs warn: local, opt-in, can be deleted.

---

### P-37. GraphQL schema: root operations, not flattened fields

**Wave:** 3 — **pulled forward before v0.10.1** (a correctness bug in the shipped API layer, not new scope) · **Priority:** P0 for GraphQL repos · **Estimate:** 1–1.5 days · **Depends on:** — · **Status:** `done` 2026-12-06 in the working tree — [ADR-034](KNOWLEDGE_BASE.md#adr-034-graphql-gql-nodes-are-root-operations-nested-resolvers-are-attached-not-promoted-p-37); independent tester verdict **PASS**.

#### Problem

On `dmp-backend` the graph holds 140 `gql` nodes, but only 34 are real root fields: `queryMixin`/`mutationsMixin` return `{<typeName>: {fields}}`, and the extractor publishes the nested `extensions` as roots. True roots (`order`, `account`, `user`, `providerConfig`, `me`, …) are missing, subscriptions are 0/12 (computed enum keys), and two Query roots are lost to barrel re-exports. Cross-repo matching with the frontend codegen: **30 of 107** client operations.

#### Result

- `gql` id = root operation field only (`Type.rootField`); nested explicit resolvers are attached to the root with `RESOLVES` (wrapper + each `extensions` resolver). No nested `gql` nodes.
- Computed keys resolved through enum/const tables (subscriptions); barrel re-exports; namespace from `new CustomGraphQLObjectType({name})`; `subscribe` as a resolver target.
- Client alias (`result: project { … }`) resolves to the real field for the `gql:` id.
- Docs: [NODE_IDS.md](NODE_IDS.md), [EXTRACTORS.md](EXTRACTORS.md), changelog; golden snapshot updated deliberately.

#### Acceptance criteria

- [x] dmp-backend: Query **61** / Mutation **52** / Subscription **12** (125 total), phantom **0** (was 106), missing **0** (was 91); 12/12 subscriptions `RESOLVES` 0.70.
- [x] dmp workspace: matched client operations **104/107** on the reference set (was 30), subscriptions **10/10**; fresh frontend extraction **114/115**, the only miss is the pre-existing `gql:Query.const` false positive.
- [x] Every resolved root has `RESOLVES`; `gql_without_resolves` 0; data paths kept for all 34 shared roots and **no client-facing operation lost a data path** (old 76/140 → 23/125; the rest are 70 external, 14 CRUD-only → P-38, 12 event subscriptions, 4 deep, 2 static catalog).
- [x] Unit fixtures: namespaced mixin, computed enum keys, barrel, `subscribe`, alias, negative factory case (T6′), `scope`-on-mutation guard.
- [x] `cargo test --workspace --no-fail-fast` **919 passed / 104 suites / 0 failed**, fmt clean, no existing golden changed; `ctxspan index` on fresh backend/frontend copies; docs + STATUS measurements updated.
- [x] No nested-field model, no `gql_field` kind, no 3-segment ids (deferred — ADR-034; **superseded by P-38 / [ADR-035](KNOWLEDGE_BASE.md#adr-035-field-level-gql-nodes-under-a-root--p-38-generated-crud--collection), 2026-12-06**).

---

### P-38. GraphQL: nested operation fields + generated CRUD → collection

**Wave:** 3 · **Priority:** P2 · **Estimate:** 1–2 days · **Depends on:** P-37 · **Status:** `done` (2026-12-06, [ADR-035](KNOWLEDGE_BASE.md#adr-035-field-level-gql-nodes-under-a-root--p-38-generated-crud--collection)).

`get`/`list`/`create`/… from `queryMixin`/`mutationsMixin` come from shared helpers, so after P-37 a CRUD-only namespace (`Query.job`) had `RESOLVES → commonResolve` and ended at `no_data`. P-38 promotes the fields the mixin actually builds to nested `gql` nodes under the unchanged root (`gql:Query.job.list`, `gql:Mutation.audienceQuery.advertiser.create`) and gives a generated leaf a **direct** `READS`/`WRITES` edge to `collection:<Model>` when the type provably maps to a service model (`super('<Lit>')`, `super(Model.modelName)`, `this._model = mongoose.model('<Lit>')`, or a guarded factory by name equality / model literal). No proof → no edge (the leaf stays `no_data`); inherited CRUD methods get no `RESOLVES`. A nested field is not a coverage hole, is a server candidate in `workspace`, and does not flood `span`/`impact`.

#### Acceptance criteria

- [x] Root ids/edges byte-identical: 2-segment subset **125 = Query 61 / Mutation 52 / Subscription 12**; total `gql` nodes **404** = 125 + 274 (3-seg) + 5 (4-seg); leaf projection **325** == the `resolvers.map.json` oracle, **missing 0 / phantom 0**; containers 79.
- [x] P-38 data reach **64 / 113** generated leaves (gate ≥ 62): 10 explicit-service + 54 factory name equality; extensions stay on their own resolvers; `route-to-data gql:Query.job.list` → `collection:Job` + `JobService.list`.
- [x] `gql_without_resolves 0` (roots only); `--jobs 1` ≡ `--jobs 4`; `/api/kinds?kinds=gql&limit=2000` returns all 404.
- [x] dmp-frontend workspace match **114/115** fresh (≥ 104/107 reference), subscriptions **10/10**, `client_operations 114` unchanged.
- [x] Unit tests (18 extractor + core: `is_root_gql_id`, root-only coverage/`no_resolver`, nested impact→collection, workspace server role, span flood control, explain text) + fixtures/goldens `v0.10.2-graphql-nested`, `v0.10.2-gql-crud` + E2E `v0102_graphql_nested`; existing goldens unchanged.
- [x] `cargo fmt --all --check` clean; `cargo test --workspace --no-fail-fast` **956 passed / 105 suites / 0 failed**.

---

## 7. Work order and gates

| Wave | Items | What must be true to move on |
|---|---|---|
| **1. First impact** | P-01, P-02, P-03, P-04 | On 3 external repos: installation → `impact` < 5 min; impact finds ≥1 route/table in ≥80% of changed files; no golden regressions |
| **2. Impact in the process** | P-05, P-06, P-07, P-08 | ≥5 PRs with one updatable comment; reviewers use the checklist; false criticals < 20%; `explain` answers "why" |
| **3. System depth** | P-09, P-10, P-11, P-37 | Cross-repo demo (producer → consumer); field-level precision ≥ 80%; a decision on `this._model` recorded; GraphQL root-operation contract (P-37, before v0.10.1) |
| **4. Coverage** | P-12…P-17 | Only after demand: Go / OpenAPI / packages / parallel / registry / usage log |

**Rule:** do not start P-12 (Go) and P-15 (OpenAPI) until wave 2 is closed and there is confirmed user demand. Do not start embeddings, HTTP MCP, tsc, lazy serve — they stay out of scope (AGENTS.md).

**Time guide for one agent** (P-03/P-04 can be parallelized with P-01; P-05/P-07/P-08 with P-06):

| Wave | Sum of estimates | What it really delivers |
|---|---|---|
| 1 | ~9–15 days | impact works, MCP, installation in 3 hosts, demo |
| 2 | ~11–18 days | PR comment, severity, explain, change visualization |
| 3 | ~12–21 days | cross-repo, field-level, a decision on `this._model` |
| 4 | ~20–35 days | Go, OpenAPI, parallel, packages, registry — only on demand |

---

## 8. Non-goals (do not do in this backlog)

- Embeddings / RAG / "semantic search" (OQ-14) — only by a separate decision.
- HTTP MCP / server / cloud / accounts.
- tsc, rust-analyzer, semantic invalidation.
- Neo4j or an external graph DB.
- Env values and secrets in the graph.
- The phrase "safe to delete" / "complete list".
- 100% coverage of all routes and tables.
- Code snippets in MCP by default (OQ-13).
- Automatic code editing by the agent.
- Terraform / Kubernetes / gRPC / Protobuf / feature flags — until separate demand.
- Merging the `graph.db` of several repos into one database.

---

## 9. Protocol for the implementing agent

### 9.1. How to take a task

1. Read `AGENTS.md`, `docs/STATUS.md`, this file.
2. Pick the **first unblocked** item in wave order. If the item's `Status: todo`, set `in progress (YYYY-MM-DD, branch)`.
3. Within the item — the first incomplete subtask from "How to do it". Do not do the whole item in one diff if it is large.
4. If the item requires a product decision (for example, the workspace format), take the default from section 10 and move on; do not block without need.
5. If a blocker lasts > 30 minutes — record it in `## 11. Blockers` and ask the user.

### 9.2. Definition of Ready

- [ ] The problem and the result are clear.
- [ ] The files/functions to change are known.
- [ ] Acceptance criteria are verifiable.
- [ ] Dependencies are merged.
- [ ] No open product decision (or there is a default).

### 9.3. Definition of Done

- [ ] All acceptance criteria of the item/subtask are met.
- [ ] Unit + E2E where the graph/CLI changes; golden when nodes/edges are added.
- [ ] `cargo fmt --all`; `cargo test --workspace` — exit 0.
- [ ] JSON is additive; old fields are not renamed.
- [ ] If the graph changed: `cargo run -p ctxspan -- index .`; reload MCP; `find`/`stats` on the new node.
- [ ] Docs: README / CONFIG / NODE_IDS / GOLDEN_GRAPH / STATUS (Last session + Dogfooding).
- [ ] No "safe"/"complete list"; no secrets; no network calls by default.
- [ ] Performance is within budget: MCP p95 < 100 ms; impact < 500 ms on 10k nodes.
- [ ] The item status is updated; measurement numbers are added.

### 9.4. Report template

```md
### P-XX — <title>
**Status:** done / partial / blocked
**What was done:**
- ...
**Tests:**
- `cargo test --workspace` — exit 0, N suites
- E2E: ...
**Numbers:**
- fixture: ...
- live: ...
**Risks/debt:**
- ...
**Next step:**
- ...
```

### 9.5. Commits

- Only on an explicit user request.
- One item/subtask — one meaningful commit.
- Message: imperative, "why", 1–2 sentences.
- Do not bypass hooks.

---

## 10. Product decisions (defaults, unless the owner says otherwise)

| ID | Question | Default | Why |
|---|---|---|---|
| D-1 | Host order | Cursor → Claude Code → VS Code → Windsurf | Cursor is the largest; Claude Code is second; VS Code — Copilot |
| D-2 | PR comment by default | Enabled for PR, disabled for push | The comment is the main value channel; push should not spam |
| D-3 | Tests in impact | Excluded by default, `--include-tests` | Test noise is the main dogfood complaint |
| D-4 | Cross-repo auto-links | topic/queue/exchange/env — auto; route — explicit only | `/health`, `/` produce false matches |
| D-5 | Field-level first ORM | Prisma | `column:` from the schema already exists; the easiest |
| D-6 | Go | After wave 2 and confirmed demand | Expensive; does not block impact |
| D-7 | Telemetry | No network; only an opt-in local JSONL later | Privacy is part of the positioning |
| D-8 | `impact` seed nodes | Leaves; `file`/`mod` — fallback | Otherwise one file pulls in the whole repo |
| D-9 | `impact` default depth/limit | 3 / 50 | Like `blast_radius`/`neighbors`; predictable |
| D-10 | Default `impact` format | `text` for CLI, JSON for MCP | A human reads the terminal; the agent — JSON |

---

## 11. Blockers

> Filled in by the agent. Format: date, item, what is needed, from whom.

_Empty for now._

---

## 12. Appendix: code map for the implementer

| What | Where |
|---|---|
| CLI commands and `run_index` | `crates/ctxspan/src/cli.rs` |
| MCP tools | `crates/ctxspan-mcp/src/server.rs` |
| Installation | `crates/ctxspan/src/setup.rs` |
| Upgrade | `crates/ctxspan/src/upgrade.rs` |
| Watch | `crates/ctxspan/src/watch.rs` |
| Visualize HTTP/UI | `crates/ctxspan/src/visualize.rs`, `crates/ctxspan/assets/` |
| Core query types | `crates/ctxspan-core/src/query.rs` |
| SQLite store | `crates/ctxspan-core/src/store.rs` (has `nodes_with_paths`) |
| petgraph / BFS / blast | `crates/ctxspan-core/src/memory.rs` |
| Multi-graph | `crates/ctxspan-core/src/multi.rs` |
| Session | `crates/ctxspan-core/src/session.rs` |
| Span/context | `crates/ctxspan-core/src/span.rs` |
| Cycles/hubs/path | `crates/ctxspan-core/src/cycles.rs` |
| Index pipeline | `crates/ctxspan-core/src/indexer.rs` |
| File discovery | `crates/ctxspan-core/src/discover.rs` |
| Golden check | `crates/ctxspan-core/src/golden.rs` |
| E2E | `crates/ctxspan/tests/` |
| Fixtures | `fixtures/`, golden — `fixtures/golden/` |
| CI | `.github/workflows/ci.yml`, `.github/workflows/release.yml` |
| OpenCode plugin | `.opencode/plugins/ctxspan.ts` |

**Existing helpers that should not be reinvented:**

- `GraphStore::nodes_with_paths(&[String])` — nodes by exact path.
- `GraphStore::edges_touching_nodes(&[String])` — edges around nodes.
- `MemoryGraph::blast_radius(...)` — incoming BFS.
- `MultiGraph::nodes_on_path(...)` — nodes along a path with root.
- `is_test_source_path` / `test_path_condition` — test paths (extend, do not duplicate).
- `DEFAULT_LIMIT`, `DEFAULT_*_DEPTH`, `MAX_NEIGHBORS_DEPTH` — limits.
- `answer_json` — `stale`/`root` on the response.

---

## 13. Market angle (why this will work)

- **Distribution through PRs.** A PR comment is an organic demonstration of the product to the whole team. One reviewer installed it — the team saw it.
- **Positioning that is not copied in a week.** GraphLens/codegraph do code graphs; Sourcegraph — search; CodeRabbit — review. The intersection of "local system graph + change impact + privacy" is still free.
- **Honesty as a feature.** In a world where AI agents lie confidently, "we show what we do not see" is trust and differentiation. Do not give up `partial`/`unlinked`.
- **Open source + local-first.** No cloud, no accounts, no leaks. This removes the main adoption blocker in regulated teams.
- **Monetization later.** Hosted cross-repo graph, team policies, CI analytics — only after traction. Not part of this backlog.

---

## 14. What counts as success in 8–10 weeks

1. A user installs the binary, runs `setup --host cursor`, `index`, makes a PR — and gets a comment with impact **without extra questions**.
2. On 3 real repositories `impact` finds a concrete target in ≥ 80% of changed files; false "safe" — 0.
3. Two people on the team use the same PR comment; nobody installs anything extra.
4. `explain` and `partial`/`unlinked` let the agent honestly say "the graph does not see this" instead of "nothing is affected".
5. All existing goldens and MCP contracts are alive; the product has not broken what it already does.

---

_This document is alive. When an item is closed, update `Status`, add numbers and a link to the PR/commit. Do not delete items: keep closed ones with `done` and a date._
