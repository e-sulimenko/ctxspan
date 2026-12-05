# Graph visualization

> **Date:** 2026-12-05. Slices 1, 2 and 3 are in the code.  
> Command: `ctxspan visualize`. The page reads an already built `.ctxspan/graph.db`.  
> Live status: [STATUS.md](STATUS.md). US-7.3 in [USER_STORIES.md](USER_STORIES.md) — the command `ctxspan visualize`.

A page for humans. It draws a slice of the graph around a question. On Langfuse the index has about 25 thousand nodes and 67 thousand edges; the whole graph does not fit on a canvas.

This is not HTTP MCP. The agent still talks to `ctxspan serve` over stdio. No new MCP tool is added.

---

## What the page can do

Three slices. Each next one starts after the previous one opens in the browser and passes the tests.

| Slice | On screen |
|------|-----------|
| 1 | Search, a neighborhood with an edge filter, `CALLS` and `IMPORTS` cycles, file and line on click |
| 2 | Route → data path, hubs by `CALLS`, `coverage` holes, the `boundaries` boundary |
| 3 | A «Изменения» ("Changes") tab with severity and filters, a path between any nodes, callers within 1–2 hops |

On every response, if the index is older than an hour or has no `indexed_at`, a `stale` line with `stale_reason` sits on top. A fresh index does not show that line.

An empty cycle list does not prove that there are no cycles at runtime. A call through a variable and SQL through `format!` do not get into the graph. A cycle the page finds is static: those nodes reference each other in the code that the extractor recorded.

A node with zero incoming `CALLS` is labeled «нет статических вызовов» ("no static calls"). The page does not write the word «неиспользуется» ("unused").

Clicking a node does not change the drawing. A card opens on the right: name, kind in Russian, `path:line`, the id and the relations of **this** drawing — who references and what it references. «Показать окрестность» ("Show neighborhood") requests the neighbors again. «Кого заденет» ("Who is affected") calls `GET /api/blast` — an incoming walk, the same as the CLI `blast-radius`, including incoming `IMPORTS` / `EXTENDS` / `IMPLEMENTS`. The button stays pressed while that scope is on the canvas. Outgoing relations are not part of the scope. The caption is Russian and counts the nodes in scope (`узлов в охвате: N`); the raw English `summary` / `advisory` stay inside the collapsed «Оговорка инструмента» details. An empty walk does not mean that a change affects nobody.

The «На рисунке» ("On the drawing") filter hides edges of the already open drawing. «Все» ("All") shows every edge. «Код» ("Code") — calls, imports, inheritance, implementation. «Данные» ("Data") — route, read, write, queues, GraphQL. «Экран» ("Screen") — renders and hook. The caption says how many edges remain and how many are hidden. The set does not load a new walk: if the drawing has only calls, «Код» and «Все» look the same, and the caption says there is nothing to hide. «Показать окрестность» still goes to the server with the checked kinds.

---

## Where the following features come from

This is not a product review. Below are cases where a dependency graph answered a specific question, and what was done on screen for that.

| Who and the task | What they did with the graph | What follows from it for the page |
|--------------|----------------------|-----------------------------------|
| Hudson River Trading, Python at millions of lines. Importing any module in the tangle pulled the whole tangle, startup reached 30 s | A module graph by `import`. They looked for the path "why A pulls B", the edge whose removal breaks the cycle, and the layer that imports the layer above | A path between two modules over `IMPORTS`, with files on the edges. Today there is a module graph and a cycle list, but no path between a pair |
| Thermo Fisher, TEM architects. 14 people at the demos | At the component level the cycle was lost among the edges. Rising to the subsystem level made it visible at once. From a violation they drilled down to the files that created it | Rising is already partly there: the «Модули» ("Modules") tab. Missing: one button from a function to "show its module" and the reverse drill-down to the import file |
| Moose / CycleTable, 33 packages, 42 minimal cycles | The developer considered 11 dependencies superfluous. 9 of them were shared by several cycles and broke 40 of 42. A matrix of shared edges found them faster than a node drawing | In the cycles tab, rank the edges that belong to more than one component and show how many cycles each one breaks |
| Apache defects (PR 1352 and neighbors). A crash in `cgi` was blamed on recent log changes | They walked the dependency graph from the functions changed in that window to the crash site. A path was visible, not a list of commit files | «Кого заденет» ("Who is affected") already draws an incoming walk from a column, table, env var or function. Missing the second step: mark the nodes from the file list on the same drawing |
| Sourcegraph at 1Password, Criteo, Lyft. A question before editing a shared library: who calls it | Clicking a symbol opened a panel: the definition (`file:line`) and all references. Lyft searched the calls of a deprecated service across thousands of repositories that way, without walking the teams | The card on click is that technique. References on the canvas are limited to the current drawing; the full list of incoming `CALLS` up to two hops is served by the page in a separate tab |

The page does not write "this code can be deleted" and does not write "the change is safe". An empty scope and an empty cycle list remain a caveat, as in the CLI answers.

### What to enable next

The recommended options from this list are on the page.

The order is: first narrow the already open drawing, then the questions the graph can already answer. A new request does not silently replace the drawing: as with the «На рисунке» filter, the text under the canvas says what is shown and what is hidden.

The drawing:

1. Keep the marked nodes. A normal click still opens the card. A node is marked separately, the card has "Hide", above the canvas "Keep marked" and "Show all". The edges of a hidden node leave together with it. The set does not request the graph again. This is the answer to "of thirty modules I need five".
2. Search over the open drawing. A name narrows the highlight of nodes already on the canvas and does not start a new `find`. That is how five modules are marked by name instead of walking the picture.
3. Clicking an edge opens the file and line of that relation, if the response has `provenance.file` and `provenance.line`. Today the card says where the node lives and does not say by which line it is connected to its neighbor.
4. From a node card, open `path:line` in the editor. The path no longer has to be copied from a monospaced line.
5. Neighborhood depth on screen, from 1 to 5. Today the walk is always depth 2, and this is not stated anywhere.
6. A short Russian caption next to the server's English `note`: cycles, hubs, modules, scope. The meaning of the caveat is the same, the page does not write "safe" and "unused".

Questions. Each has a wording, options on the page and a recommendation.

7. **Done in slice 3.** Why does module A import module B at all, if there is no direct line about B in the code of A?
   - Show only the direct edge, if there is one. A chain through other modules is not visible.
   - Show the shortest chain of modules from A to B and the file at each step.
   - Recommendation: the second one. Two fields "from" and "to". A direct edge is a special case of a chain of one step.

8. There are many cycles in the list. Which single relation should be removed so that several break at once?
   - Keep it as is: a click opens one cycle in full.
   - Under the list, show the relations that belong to more than one cycle and the number of cycles for each.
   - Recommendation: the second one. The cycle list is not replaced, these relations sit above it. Clicking a relation draws only the cycles that contain it.

9. I am looking at a function. Which module is it in and who imports that module?
   - Look up the module manually on the "Modules" tab.
   - On the function card, a button "Its module": the drawing switches to that module and its imports.
   - Recommendation: the second one. The reverse step is clicking an import edge and the file from item 3.

10. **Done in slice 3.** Who calls this function? On the drawing the neighbors are only up to two hops, and some calls did not get there.
    - Increase the neighborhood depth.
    - A separate "Who calls" list: all incoming calls, not only the ones already on the canvas. The CLI already has such an answer.
    - Recommendation: the list. The neighborhood depth also draws the neighbors of neighbors and clutters the canvas again. The list answers the question directly.

11. **Done in slice 3.** I changed these files. Which nodes on the "who is affected" drawing lie in them?
    - Highlight nothing: the drawing already shows the scope.
    - A field with a list of files. Nodes from those files are highlighted on the same drawing.
    - Recommendation: the second one, and do it last. The page has no file-list field yet, and without it there is nothing to highlight.

Not included until there is a separate request: a canvas of the whole repository, merging several `graph.db` files, remembering hidden nodes between runs, a second filter by node kind, embeddings, HTTP MCP.

---

## Decisions that are not revisited during a slice

- One graph: the one the CLI finds by walking up from the current directory. Several `--config` are not merged on one canvas. For a foreign graph — `--config` once, as with `index`.
- Listen only on `127.0.0.1`, the OS picks the port. The URL is printed to the terminal. The `--no-open` flag does not open the browser. That is how the test starts the page and reads JSON.
- Stop — Ctrl-C. No separate daemon is left behind.
- HTML, CSS and JS live in `crates/ctxspan/assets/` and get into the binary via `include_str!`. There is no separate npm project. Drawing — vendored Cytoscape (MIT), one file `cytoscape.min.js`. No network is needed to open the page.
- HTTP — this page only. The `tiny_http` dependency. It does not change the agent routes.
- Canvas limit — `DEFAULT_LIMIT` (50), as in the CLI. If the walk hit the limit, the screen shows `omitted_by_limit`. The default neighborhood depth is `DEFAULT_NEIGHBORS_DEPTH` (2), the ceiling is `MAX_NEIGHBORS_DEPTH` (5).
- Edge kinds on the filter: `CALLS`, `IMPORTS`, `HANDLES`, `READS`, `WRITES`, `PUBLISHES`, `CONSUMES`, `RESOLVES`, `RENDERS`, `USES_HOOK`, `EXTENDS`, `IMPLEMENTS`. `DEFINES` is not part of the default walk, as in `MemoryGraph`.
- An edge shows `kind` and `confidence`. A node shows `id`, `kind`, `name`, `path`, `line`.

---

## Slice 1

### 1. Cycles in the core

File: `crates/ctxspan-core/src/memory.rs` (or `cycles.rs` next to it, if the function bloats `memory.rs`).

Input: `MemoryGraph`, an edge kind (`CALLS` or `IMPORTS`), a component limit.

`CALLS`:

1. Keep the edges of this kind between `fn` nodes.
2. Strong components via `petgraph::algo::tarjan_scc`.
3. Drop a component of one node without a self-loop.
4. Keep a component of one node with a self-loop and mark it `recursive: true`.
5. Sort the rest by node count, descending.
6. Truncate with the limit. The tail — `omitted_by_limit`.

`IMPORTS`, collapse to modules before SCC:

1. A `mod`, `pkg`, `crate`, `file` node stays itself.
2. A Rust id with `::` collapses to the prefix up to the last `::` and kind `mod`.
3. A TS id `fn:path#name`, `class:path#name`, `component:path#name` collapses to `mod:` plus the path without the extension.
4. An edge goes from the source module to the target module. A loop inside one module is dropped.
5. Then the same SCC, without marking function recursion.

Response, `crates/ctxspan-core/src/query.rs`:

```text
Cycle { nodes, edges, recursive }
CyclesResponse { kind, cycles, omitted_by_limit, note }
```

`note` — one phrase: the list is static, an empty list does not prove there are no cycles at runtime.

Test in `ctxspan-core`: three functions A→B→C→A, recursion D→D, an edge E→F without a return. The response has the ABC cycle and the D recursion. E and F are absent. A second test: `mod:a` imports `mod:b`, `mod:b` imports `mod:a`, plus an internal import of the module into its own function. The response has one cycle `mod:a` ↔ `mod:b`.

### 2. Query from the graph on disk

`GraphSession` and `MultiGraph` get `cycles(kind, limit)`. With several graphs and no `root`, `MultiGraph` behaves like `callers`: an empty list and `partial` if a name is not needed and there are several graphs. For visualize the graph is one, this path is needed only to stay in line with the other queries.

The existing `answer_json` already attaches the `stale` field to the response.

### 3. Command

`crates/ctxspan/src/cli.rs`: the variant `Visualize { path, config already on Cli, no_open }`.

`crates/ctxspan/src/visualize.rs`:

1. If there is no graph — the message "run ctxspan index first" and a non-zero code. A page with an empty canvas is not opened.
2. `tiny_http` on `127.0.0.1:0`.
3. Print the URL.
4. Without `--no-open`, open the browser: `open` on macOS, `xdg-open` on Linux, in WSL — `wslview` or `cmd.exe /C start`, `cmd /c start` on Windows. A failure to open does not crash the server: the URL is already printed.
5. Spin until Ctrl-C.

Slice 1 routes:

| Method and path | Body |
|--------------|------|
| `GET /` | HTML |
| `GET /cytoscape.min.js` | the vendored file |
| `GET /api/meta` | `stats` and the `stale` marker |
| `GET /api/find?q=` | the same response as the CLI `find` |
| `GET /api/neighbors?id=&depth=&kinds=` | `NeighborsResponse` plus `omitted_by_limit`, if the walk already counts it; otherwise pass `omitted` from `NeighborsSubgraph` into JSON, currently `NeighborsResponse` does not expose that field |
| `GET /api/cycles?kind=` | `CyclesResponse` |

`kinds` — a comma-separated list. An empty list means the default kinds, without `DEFINES`.

A foreign path and a foreign method — 404 without a graph body.

### 4. Page

`crates/ctxspan/assets/visualize.html` and the CSS next to it. No bundler.

Screen:

1. A search field. Typing calls `/api/find`. Several matches — a list, one — straight to the neighborhood.
2. A Cytoscape canvas. The selected node in the center, neighbors around it (`breadthfirst` from it). Labels — `name` if present, otherwise a short tail of `id`.
3. Checkboxes for edge kinds. Changing the set requests `/api/neighbors` again for the selected node.
4. Clicking a node selects it and requests its neighborhood. On the right a card: `id`, `kind`, `path`, `line`.
5. A cycle list with a `CALLS` / `IMPORTS` switch. A click draws only the nodes and edges of that component, not the whole neighborhood.
6. If `omitted_by_limit` in the response is greater than zero, a number under the canvas says how many nodes the walk did not return.
7. If `meta.stale`, a bar on top with `stale_reason`.

Node color by `kind`, edge color by `kind`. `confidence` below 0.8 — dashed, the number on the edge label.

### 5. Checking slice 1

- Unit from step 1.
- An HTTP test in `crates/ctxspan`: start the server with `--no-open` on a temporary `graph.db`, `GET /api/cycles?kind=CALLS` contains the cycle from the fixture, `GET /api/find` finds a known name, `GET /` serves HTML.
- `cargo fmt` and `cargo test -p ctxspan-core --lib cycles` plus the visualize test.
- Docs: a row in the CLI table [README.md](../README.md) and [PROJECT_OVERVIEW.md](PROJECT_OVERVIEW.md) §5.9, a paragraph in [CONFIG.md](CONFIG.md). Mark US-7.3: the page exists, the command `ctxspan visualize`.

Slice 1 is done when `ctxspan visualize` in a repository with an index opens the page, the search `watch_ignored` draws a neighborhood with the file line, and the `CALLS` cycle list matches the unit test.

---

## Slice 2

Do it after slice 1. There are no new traversal algorithms here except hubs. The rest are existing answers on the same page.

### 6. Hubs

A function next to the cycles. Using `CALLS` edges, count the incoming and outgoing degree of `fn` nodes. Two lists, each no longer than 20: "called most often", "call the most themselves". A node with zero incoming does not get into these twenty. No separate caption is made for zero incoming: it is not proof of dead code.

`GET /api/hubs`. Test: a function with three incoming ranks above a function with one.

On the page, two columns. A click loads the neighborhood of that function.

### 7. Path to data

`GET /api/route?id=` returns `RouteToDataResponse` as is, together with `unlinked` and `omitted_by_limit`.

The field accepts `route:…` or `gql:…`. The canvas draws the edges of the response left to right: route, handler, table or topic. If there is `unlinked`, text under the canvas, without the word "safe".

An HTTP test on a fixture where the route has `HANDLES` and `READS`: both nodes are in the JSON.

### 8. Holes

`GET /api/coverage` returns `CoverageResponse`.

A list on the right, grouped by `missing`. Clicking a hole selects the node and shows its card. The neighborhood for a hole is requested with the same `/api/neighbors`. A hole with one static edge does not get into the list: that is how `coverage` already counts.

### 9. Package boundary

The field accepts an id `pkg:`, `crate:` or `mod:`. `GET /api/boundaries?id=` returns `BoundariesResponse`.

Two columns, `imported_by` and `imports`. A click draws these `IMPORTS` edges and the nodes at their ends. Internal imports, which `boundaries` already drops, do not appear on the canvas.

### 10. Checking slice 2

- Unit for hubs.
- HTTP tests for `/api/hubs`, `/api/route`, `/api/coverage`, `/api/boundaries` with a small `graph.db` in temp, no browser.
- A manual pass in the browser on the graph of this repository: a hub, one route from the `fixtures/data-slice` fixture, one `coverage` hole, the boundary `pkg:pg` if it is in the fixture index. The graph of graph-ai itself has no routes, for the path to data you need `data-slice` via `--config`.

Slice 2 is done when these four blocks are visible on the same page and a click on a list row draws the corresponding piece.

---

## Slice 3

The third slice answers the reviewer's question: "here are my changed files — what do they touch, and how is that connected". There are no new extractors or nodes; it uses `ImpactResponse` (P-01/P-06) and a new path walk over already indexed edges.

### 11. CLI

```bash
ctxspan visualize --since origin/main
ctxspan visualize --files src/users.ts src/routes.ts --limit 100 --include-tests
ctxspan impact --files src/users.ts --format json > /tmp/impact.json
ctxspan visualize --impact /tmp/impact.json
ctxspan visualize --from "POST /api/users" --to column:public.users.email
ctxspan visualize --callers saveUser --callers-depth 2
```

- Any of `--files/--since/--staged/--working-tree/--stdin` enables the changes mode: the change set is read once at startup (git — only there too), the `impact` response is embedded into the page. `depth` (1–5), `limit` (1–500), `include-tests` without change flags — a clap error, code 2.
- `--impact FILE|-` embeds a saved `ctxspan impact --format json`; git is not invoked. `--impact` together with change flags — code 2. A broken schema — code 1 before the URL is printed.
- `--from/--to/--kinds/--direction/--path-hops` enable the path mode. `--depth/--limit` without change flags, `--kinds/--direction/--path-hops` without `--from/--to`, and `--callers-depth` without `--callers` — code 2.
- Old runs without the new flags work as before: an empty page and search.
- HTTP does not invoke git: `/api/impact` accepts only `files`. `--since/--staged/--working-tree` — only at CLI startup.

### 12. Data on the page

`GET /` is served dynamically: a single JSON object is substituted into the template in `<script id="ctxspan-init" type="application/json">`. The `ctxspan.visualize.v1` contract: `combined` (true when both `impact` and `path` are embedded), `impact` (exactly `ImpactResponse`), `path` (`PathResponse`), `callers` (`id`, `depth`, `data`). `<`, `>`, `&`, U+2028/U+2029 are escaped, so `</script>` in an id does not break the page. The full graph is not embedded: `affected` is limited by `--limit`, `path` — by `--path-hops`, callers — by `DEFAULT_LIMIT`.

### 13. Impact overlay

- `changed` — seed nodes (a thick black ring), `affected[].node` — targets.
- `via` in the response always goes from the seed to the parent. For `direction: "dependent"` the real edge is the reverse one, so the client unrolls the chain: `target —kind→ … —kind→ seed`; for `effect` — `seed —kind→ … —kind→ target`. Edges without confidence: the impact contract only has the confidence of the whole chain.
- Target ring: color — severity (`critical/high/medium/low`), style — direction (solid = dependent, dashed = effect). Intermediate `via` nodes that are not in the response are drawn as dimmed placeholders.
- The "Changes" tab: a summary, a list of targets with severity/distance/relation, `unmatched_files`, `unlinked`, `advisory`. Severity and direction filters only hide what is already drawn; they make no new requests. "Recompute by files" calls `/api/impact` with the `files` from the embedded request.
- Clicking a target shows `distance`, `via`, `relation`, the chain confidence, and dims the other nodes. An empty `affected` is accompanied by `advisory`; there is no word "safe".

### 14. Path

`GET /api/path?from=&to=&kinds=&direction=&max_hops=` — `PathResponse`. The search is a deterministic BFS with predecessors in `MemoryGraph`:

- Neighbors are sorted by `(kind, id)`, so two paths of equal length always give one result.
- `direction=out|in|both`; the edges in the response keep their real direction (with `in` the chain goes against the arrows, the legend says so).
- `max_hops` 1–12 (default 8), node budget 5000 (`partial` and `status:"limit"` when exhausted), `DEFINES` is not part of the default set.
- `status`: `ok`, `same`, `not_found` + `reason` (`missing_node`/`no_path`), `ambiguous`, `limit` + `reason` (`budget`/`max_hops`). Non-`ok` ones have `note` and `next_step`; an empty path does not prove there is no relation.
- UI: the "Between nodes" form on the "Path" tab, row-layout as in route-to-data, edges of class `on-path`, clicking a node shows "step i of N".

### 15. Callers

`GET /api/callers?id=&depth=1|2&limit=` stays compatible: `symbol` and `callers` do not change (direct incoming `CALLS`). Added: `depth`, `nodes`, `edges`, `partial`, `omitted_by_limit`, `note` — an incoming `CALLS` walk. `depth` outside 1–2 or `limit` outside 1–500 — 400. On the node card: a list of direct calls and the "Draw callers" button with depth 1/2; classes `caller-1`/`caller-2`, in the card "direct call" / "1 hop away". `blast_radius` with the single kind `CALLS` does not pull `IMPORTS`/`READS`.

### 16. State in the hash

`#sel=<id>&tab=<name>&from=&to=&kinds=&dir=&hops=&callers=&cd=` is read after the embedded state; missing keys are taken from it. `history.replaceState` — without growing history. Impact JSON and severity filters do not get into the hash.

### 17. Checking slice 3

- Core: `shortest_path_*` — direct/step path, `same`/`missing`/`no_path`, kind filter, `in`/`both`, determinism, budget; serde shape of `PathResponse`; several graphs without `root`.
- HTTP: `/api/impact` (severity, limit/omitted, unmatched), `/api/path` (ok, reverse, missing, 400 on boundaries), `/api/callers` (2 hops, 400 on depth 3, the old response).
- Page: `ctxspan-init` parses, tab/legend markers are in place, HTML without external URLs and `@import`, page size < 512 KiB, init < 256 KiB, `</script>` in an id is escaped.
- Golden: `fixtures/golden/v0.10-visualize-path.json`, regeneration `UPDATE_VISUALIZE_GOLDEN=1 cargo test -p ctxspan --test visualize path_golden`.
- A manual run: `--files` + `--from/--to` on `fixtures/fullstack-slice`, `--working-tree` on the repository itself, `--callers-depth 2`.

Slice 3 is done when a page with `--since HEAD` highlights the changed nodes, tells `effect`/`dependent` apart, the path and callers are drawn and clickable, and the old tabs are unchanged.

---

## Outside these slices

Do not go here until both slices are closed and there is a separate request:

- a canvas with all nodes of the repository;
- merging several `graph.db` files on one drawing;
- HTTP MCP and the `visualize` tool for the agent;
- embeddings and the search for "where is authorization" without a name;
- `blast_radius` highlighting as a separate mode: slice 3 has impact highlighting from a change set, but the "Who is affected" button draws the previous incoming walk without severity;
- the output "this code can be deleted".

---

## Product UX — P0 iteration (2026-12-05)

The product review ([VISUALIZE_REVIEW_2026-12-05.md](VISUALIZE_REVIEW_2026-12-05.md)) showed that the page read as a graph debugger, not as a review tool. This iteration changes the surface only: **the answer first (ranked targets and files), the focused chain second, the graph as evidence**. Slices 1–3 and every HTTP endpoint stay as they were; the only contract addition is `root` in `GET /api/meta`.

### What changed

| Item | On screen |
|------|-----------|
| R1 identity | The header shows the repo name (full path in `title`), `N узлов · M рёбер`, and the index age (`свежий`, `5 мин`, `2 ч`, `3 дн`) with the exact `indexed_at` in `title`. `stale` banner is unchanged. |
| R2 first screen | A start card "Что проверить?" with two actions: "Проверить изменение" (opens the impact form and focuses the files field) and "Найти символ или маршрут" (focuses `#query`). Only `Обзор` and `Изменения` are always visible; `Циклы`, `Модули`, `Хабы`, `Путь`, `Дыры`, `Граница` live under one `Диагностика` disclosure that is open by default, shows the active name and can be collapsed. |
| R3 review without flags | The impact panel has a real form: `#impact-files` (one repo-relative path per line), `#impact-tests`, `#impact-run`. It sends repeated `files` plus `include_tests` to `GET /api/impact` and renders the same `ImpactResponse` as `visualize --files`. Empty submit is validated locally; HTTP errors keep the form with a Russian message. The dead "Пересчитать по файлам" button is gone. |
| R4 answer first | Summary (`изменено: N файлов · M изменённых узлов · K целей`) with severity chips (zero counts muted but present), then changed files and `unmatched_files`, then the ranked targets, then collapsed `Без статических связей (N)` and `Оговорка`. The raw English `reason`/`advisory` sit only inside the expanded details (and in the `title` of an unlinked row). |
| R5 targets | Compact rows: severity badge, name, second line `kind · path:line · d1 · зависит · CALLS`. Sorted severity-first, then distance. Clicking a row fits its chain (R6), shows `seed —CALLS→ … → target` with node names, edge kinds and chain confidence in `#impact-detail`, and keeps the list visible. Filters still narrow both the list and the canvas; `Показано N из M целей` is above the list. |
| R6 focus | Target click fits only that target and its `via` chain, clamped to 40–150%; the rest stays dimmed context. A one-node result is shown at 100% with "Связей в охвате нет." The zoom group has a separate `⤢` ("Показать всё") button. Dimming and filtering no longer call `fit`, so the picture does not jump. |
| R7 seeds | By default only targets, chain nodes and the seeds that start a drawn chain are drawn. `Показать изменённые (N)` adds all seeds; the fit still frames the targets. |
| R8 modules | Opening `Модули` loads `GET /api/modules`, ranks modules by degree from the returned edges (max 50) and draws a module's imports on a row click. The "Откуда/Куда" form stays below with a note that names are optional. |
| R9 search and state | Search dedupes by id, groups by `kind`, marks exact matches first (`= name`), shows `Совпадения · N совпадений`, and Enter opens the first result with a depth-1 neighbourhood. Selecting a node hides the matches. Leaving `Обзор` clears the matches and the card; a diagnostic tab without its own drawing clears the canvas and shows a per-tab Russian hint. Edge labels disappear below 0.5 zoom, node labels below 0.35. |

### Measurements on this repository

`cargo run -p ctxspan -- visualize --no-open` and `--files crates/ctxspan-core/src/impact.rs`:

- `/api/meta`: `root = /home/easulimenko/ctxspan`, 4 588 nodes / 9 893 edges, index age ≈ 54 min (3 256 s) — shown as `54 мин`, `stale` absent.
- page: 143 KiB without an embedded change set, 177 KiB with `--files crates/ctxspan-core/src/impact.rs`; no external `src="http…"`, no `@import`.
- impact: 1 file, 110 changed nodes, 18 targets (`critical 0 / high 0 / medium 11 / low 7`), 31 `unlinked`, 0 `unmatched_files`; targets are severity-first.
- default canvas: 23 nodes (18 targets + 5 chain seeds; intermediate `via` nodes are already targets) instead of 128 with all changed seeds. Chains: 11 of length 2, 4 of length 3, 3 of length 4.
- search `impact`: 7 unique matches (`fn: 4`, `mod: 3`), no duplicate rows.
- modules: 50 returned nodes / 120 edges; top by degree — `ctxspan-core` (17), `store` (14), `graph` (14), `extractor` (13), `query` (11).
- one-node blast: `fn:ctxspan-core::multi::MultiGraph.impact` returns 1 node / 0 edges; the client draws it at 100% with "Связей в охвате нет."

### Tests

`crates/ctxspan/tests/visualize.rs`: `visualize_meta_has_root_and_p0_page_markers` checks a non-empty `root` in `/api/meta`, the repeated-`files` form request, the new page markers (`#impact-files`, `#impact-run`, `#impact-tests`, `#impact-seeds`, `#start-card`, `#fit`, `Диагностика`, `Обзор`), the absence of `#impact-refresh`, the semantic-zoom classes and the collapsed unlinked wrapper. Existing size/no-network/cycle tests stay green.

Out of scope here (P1/P2 of the review): autocomplete, review checkboxes and progress, export/PNG/Markdown, i18n of server notes, clustering/aggregation, keyboard model and dark theme.

---

## Product UX — P1 iteration (2026-12-05)

P0 made the page a review tool. P1 closes the review workflow: a ranked, grouped and filterable target table with progress, discovery without exact ids, readable insight panels, an explainable node card, a textual chain, export/share and browser history. The review items are `V-09…V-20` plus `V-08` in [VISUALIZE_REVIEW_2026-12-05.md](VISUALIZE_REVIEW_2026-12-05.md). P0 (`R1…R9`) is unchanged; every existing endpoint and JSON field stays, all additions are optional.

### What changed

| Item | On screen |
|------|-----------|
| V-08 language | Russian wrapper text everywhere. Server English (`note`, `advisory`, `unlinked`, `summary`) is either mapped to Russian (`WHY_RU`, `UNLINKED_RU`, Russian cycle/hub/hole sentences) or kept in a collapsed `details` / `title`. No English paragraph is visible by default. |
| V-09 targets | Targets are grouped by file: a collapsible file head (`target-file-head`, count `N целей`) and compact two-line rows at any width: `[checkbox] name severity` / `kind · path:line · dN · направление · связь · уверенность 0.xx`. The meta line is a single `nowrap` row; only the path shrinks (ellipsis, full value in `title`) if space runs out. The 4-column `@media (min-width: 1400px)` row is gone; the sidebar is `clamp(360px, 32vw, 560px)`, so names and meta do not collapse into per-word columns. Toolbar: `#impact-sort` (severity / расстояние / файл / имя), `#impact-kind`, `#impact-file-filter`, `#impact-reset`; counter `N из M целей` with the active filters named. Rows are `<div class="target-row">` with `role="button"`, Enter/Space supported; selecting a filtered-out target clears `#impact-detail` and says so in `#impact-note`. |
| V-10 progress | A checkbox per target; `проверено N из M целей` in `#impact-progress-text`, `#impact-hide-reviewed`, `#impact-reset-progress`. State is `localStorage` `ctxspan.review.v1:<root>|<sorted files>` (per repo + change set) and dims/strikes the row (`is-done`); the canvas hides reviewed rows when `hide` is on. |
| V-11 context | `#impact-context` shows `источник изменения: файлы / с <ref> / проиндексированные изменения / рабочее дерево`; the raw token (`files`, `since:<ref>`, …) stays in the element `title`. The matched files (`… узлов в файле`, `matched_by`) and `не найдено в графе: …` follow. Summary reads `файлов: N · изменённых узлов: M · целей: K` plus omitted/test-excluded/partial flags. |
| V-12 autocomplete | `/api/find` dropdown `#search-suggest` after 260 ms; grouped by kind, exact matches prefixed `= `, deduped, `N совпадений · ↑↓ выбрать, Enter открыть, Esc закрыть`. ↑/↓/Enter/Esc and click; a selection loads a depth-1 neighbourhood and hides the matches. The last five queries live in `localStorage` `ctxspan.recent.v1:<root>` with an explicit clear row. |
| V-13 discovery | `Граница` lists `pkg:`/`crate:`/`mod:` ids (`#boundary-suggest`) and a click fills the field and runs the request; `Путь` lists `route:`/`gql:` (`#route-suggest`). Opening `Путь` fills empty `#graph-path-from` with the selected node id and empty `#path-from` with `moduleIdOf(selected)`; `Модули → Откуда` is prefilled the same way. Typed values are never overwritten. Every discovery field also has a typed per-field dropdown. |
| V-14 hubs | Full names wrap (no truncation, `title` = id), `#hubs-query` search, grouping by module with a count, degree labelled `вызывают:` / `вызывает:`, click opens the node's neighbourhood. |
| V-15 cycles | Self-recursion hidden by default (`#cycles-hide-recursive`), `#cycles-min-length` 2–6, totals `циклов: N · связей: M · скрыто фильтром: K`, shared edges labelled `рвёт N циклов` and computed from the visible cycles only, `#cycles-more` pages of 20. The active cycle stays selected across re-renders. |
| V-16 holes | Kind counters as chips (`#holes-counts`), `#holes-kind` filter, `#holes-hide-tests` on by default (server `include_tests` policy + a client regex with whitespace/path boundaries, so relative `fixtures/...` is hidden too), grouped by kind, a Russian one-sentence explanation, click opens the node. When every hole is hidden by the filter the list shows `все дыры в тестах/фикстурах — снимите фильтр`; the `показано N из M` note and chips count only visible holes. |
| V-17 node card | `Копировать id` / `Копировать путь`; each relation row shows confidence and `file:line`; `Почему?` opens `#card-why` with the Russian `WHY_RU` sentence, the edge confidence/provenance and extracted `docs/EXTRACTORS.md` lines inside collapsed `Слепые зоны`. If the editor does not open, `#editor-fallback` asks to copy the path. |
| V-18 textual chain | `#path-text` renders `A —CALLS→ B` steps with `file:line` and confidence plus a Russian status; the English `note`/`next_step` move to the collapsed `#path-raw`. Callers have depth 1–3 (`#callers-depth`, default 2) and a textual chain per caller (`шагов: N`, parent edge confidence, `file:line`), capped at 50 rows with `#callers-more`. |
| V-19 export | `#export-menu`: `Скопировать ссылку`, PNG (`cy.png`), SVG (nodes/edges/positions serialized by hand, no new dependency), Markdown report (summary, files, visible targets, reviewed marks, selected chain). The menu is right-aligned (`right: 0`, `max-width: calc(100vw - 16px)`) so it cannot widen the document; it closes on an outside click, on a tab switch, on choosing an item, and on Esc. Print CSS hides the chrome and prints the canvas plus `#print-report`. |
| V-20 history | `#crumbs` (repo / module / node / tab). Selection and tab changes call `history.pushState`; `popstate` restores the state (`applyNavState`). The hash gains `sort`, `fkind`, `ffile`, `hide`. Esc closes the autocomplete/export menu, then returns to the previous selection in the trail, then clears it. |

### Contract additions

- `GET /api/explain?id=&limit=` — the core `explain` payload for one node: `why` per edge, `incoming`/`outgoing`, `defined_by`, `extractors[]` with `doc` and verbatim `limitations`. `limit` 1–500, default 50; a missing/blank `id` or an out-of-range `limit` is 400. The UI uses it for `Почему?`; nothing in the response is new to `ctxspan explain`.
- `GET /api/callers-tree?id=&depth=1|2|3&limit=` — exactly the `/api/callers` payload plus `nodes`/`edges`/`partial`/`omitted_by_limit`/`note`, but `depth` may be 3. `/api/callers` keeps its `1..=2` contract (depth 3 is still 400), so the existing test stays green.
- `GET /api/kinds?kinds=pkg,crate,mod|route,gql&limit=` — `{"nodes":[NodeRef…]}` for the discovery lists. Only `pkg`, `crate`, `mod`, `route`, `gql` are accepted; anything else is 400. `limit` 1–500, default 50. It is a discovery list, not a graph dump.
- `GET /api/cycles?kind=&limit=` — `limit` 1–500 (default 50) caps the page; invalid values are 400.
- `GET /api/coverage?include_tests=1` — `include_tests` switches to `coverage_with_test_policy(…, true)`; the default stays false and keeps `summary.test_holes_excluded`.
- Embedded init `{"schema":"ctxspan.visualize.v1", …}` gains the additive top-level `"source"`: `{"sources":[…], "ref": <since>, "staged": bool, "working_tree": bool}`, or `null` when no change flags were passed. `impact`, `path`, `callers`, `combined` are unchanged.

### Measurements on this repository

`target/debug/ctxspan visualize --no-open` and `--files crates/ctxspan-core/src/impact.rs`, HTTP via the local server:

- `/api/meta`: 4 590 nodes / 9 841 edges, index age ≈ 45 min, `stale` absent.
- page: 232 493 bytes without a change set (25 ms cold, ~9 ms warm), 266 917 bytes with `--files crates/ctxspan-core/src/impact.rs` (all under 512 KiB); CSS 24 324 bytes; `cytoscape.min.js` served locally; no external `src="http…"`/`href="http…"`, no `@import`.
- `/api/impact?files=crates/ctxspan-core/src/impact.rs`: 32.7 ms, 1 file, 110 changed nodes, 18 targets (`critical 0 / high 0 / medium 11 / low 7`), confidence on all 18 (min 0.85); file groups start with `multi.rs` (6), `src/impact.rs` (5), `session.rs` (3).
- `/api/explain?id=fn:ctxspan-core::multi::MultiGraph.impact`: 28 ms, `incoming 0 / outgoing 8`, `why` on every edge, extractors `rust-core` (edges, 8, 1 limitation) and `typescript-core` (node kind, 12 limitations), both with `docs/EXTRACTORS.md` sections.
- `/api/callers-tree?id=fn:ctxspan::doctor::CheckBuilder.push&depth=3`: 46 nodes / 56 edges, `partial: true`; `/api/callers?…&depth=3` still 400.
- `/api/cycles?kind=CALLS&limit=500`: 119 cycles, 113 self-recursive (hidden by default), the 6 visible have lengths 20/3/3/2/2/2; `/api/cycles?kind=IMPORTS` has 2 non-recursive cycles.
- `/api/coverage`: 7 holes — 5 `READS|WRITES`, 2 `RESOLVES`, all under `fixtures/…`; `test_holes_excluded` is 0 here (the server policy does not treat `fixtures/` as tests), so the client regex hides all 7 by default (`показано 0 из 7` + the empty state), and the unchecked filter shows all 7. The fixture test proves `include_tests=1` returns a `tests/` hole the default hides.
- `/api/kinds`: `mod` returns 20, `route` 11, `gql` 6; `kinds=fn` and `limit=0` are 400.

### Browser defect fixes (2026-12-05)

Four P1 acceptance defects found in a real browser (1936 px, then 1000×700 / ≥1400 px) are fixed without new contracts:

- **V-09** — the `@media (min-width: 1400px)` 4-column target grid is removed; every width uses the two-line `check/head` + `check/meta` grid, with the name first and the severity badge after it in the head. The meta line is `nowrap`; the long path is the only shrinking item (`8ch` minimum, ellipsis, full value in `title`), so the row stays at two lines. `aside` is `clamp(360px, 32vw, 560px)` (360 px at 1000, 448 px at 1400, 560 px at 1936), so a row no longer collapses into a 70 px severity column.
- **V-16** — `holeIsTest` checks `path` and `id` separately with `(^|[\s/_.-])…([\s/_.-]|$)`, so relative `fixtures/...` matches; counters and `показано N из M` use the visible rows, and an all-hidden list shows `все дыры в тестах/фикстурах — снимите фильтр`.
- **V-19** — `.export-menu` is `right: 0` with `max-width: calc(100vw - 16px)`; a document click outside the `<details>` closes it, and `selectTab`/an item click also close it. The header is no longer clipped and the document does not scroll.
- **V-13** — `prefillRoutePath()` fills empty `#graph-path-from` with the selected node id and empty `#path-from` with `moduleIdOf(selected)` when `Путь` opens; non-empty (typed) values are kept.

Static checks after the fix: inline JS parses, CSS contains no 4-column target rule, the new strings/helpers are present, and `/api/coverage` + the new regex hide 7/7 repository holes. Browser re-check at 1000×700 / ≥1400 px (`scrollWidth === clientWidth`, field values, holes counter, row line count) remains the reviewer step.

### Tests

`crates/ctxspan/tests/visualize.rs` grew from 17 to 22 tests:

- `visualize_explain_endpoint` — `why` on the caller edge, `docs/EXTRACTORS.md` + non-empty `limitations`, `not_found` status, limit bounds 0/501 and a missing `id` → 400.
- `visualize_callers_tree_depth_three` — depth 3 reaches the second-hop caller, the old `/api/callers?depth=3` → 400, depth 4 / limit 0 / empty id → 400.
- `visualize_cycles_limit_and_coverage_test_policy` — `cycles?limit=1` caps the page, 0/501 → 400; default coverage counts and hides the `tests/` hole, `include_tests=1` returns it; `/api/kinds` returns `pkg`/`crate`/`mod` and rejects `kinds=fn`.
- `visualize_p1_page_markers` — every new marker (`search-suggest`, `export-menu`, `crumbs`, impact toolbar/progress/note, `target-list`, `hubs-query`, cycle/hole filters, `path-text`, `card-why`, `copy-id`, `callers-more`, `print-report`, boundary/route suggestions), the new helpers, `/api/kinds` + `/api/explain` wiring, size < 512 KiB, no external refs; also the defect-fix markers (`function prefillRoutePath`, the Russian holes empty state) and CSS contracts (sidebar clamp, right-aligned export menu, no 4-column target row).
- `visualize_init_reports_change_source` — `init.source` echoes `files` and keeps `staged`/`working_tree` false, `ref` null.

Static page checks (no browser in this environment): the inline script parses with an ES parser, every `getElementById`/`#id` selector resolves to a unique markup id, the HTML tag tree is balanced, and no helper function is declared twice. Browser acceptance at 1000×700 and ≥1400 px remains a reviewer step (canvas, autocomplete, progress, export).

---

## Product UX — P2 iteration (2026-12-05)

P1 made the review workflow complete. P2 makes the page a dependable daily tool at scale and for a wider audience: past the 50-node cap, a keyboard/ARIA path, legible labels and a dark theme, honest repository identity, persisted view state, one "affected" surface, a hand-off to the MCP agent, a workspace view, progress/cancel with measurement, and first-run onboarding. The review items are `V-21…V-30` in [VISUALIZE_REVIEW_2026-12-05.md](VISUALIZE_REVIEW_2026-12-05.md). P0 (`R1…R9`) and P1 (`V-09…V-20`) are unchanged; every existing endpoint and JSON field stays, all additions are optional.

### What changed

| Item | On screen |
|------|-----------|
| V-21 continuation | `Показать ещё 50` for the neighbourhood (`#omitted-more`), the affected targets (`#impact-load-more`) and callers (`#callers-load-more`); each request raises the server `limit` (50 → 100 → … → 500) and appends/re-renders while keeping the selection, filters and zoom. The active cap is a control (`#walk-limit` 50/100/200/500) and is included in the saved view. `callers-tree`, `neighbors`, `blast` and `impact` all accept the larger `limit`; the counter names what the walk dropped (`Обход не вернул N узлов`). The callers button is painted by the initial loader too, not only by `loadMoreCallers`, so `omitted_by_limit > 0` always offers the next page. |
| V-22 keyboard/ARIA | Skip link to `#panels`, visible `:focus-visible` rings on buttons/rows/tabs, arrow keys + Home/End in every `role="tablist"` (main tabs and diagnostics), `/` focuses search, `f` fits the graph, `?` toggles the shortcut help, Esc keeps the P1 behaviour. `#live` (`aria-live="polite"`) announces the selection and target counts; the last breadcrumb gets `aria-current="page"`; icon-only zoom buttons have `aria-label`. |
| V-23 zoom/theme | Semantic zoom: edge labels hide below `0.55`, node names only below `0.2`; font size is raised so rendered text stays ≥ 10 px (down to `0.12` zoom), labels have a surface-coloured halo (`text-outline`). Theme control `Светлая / Тёмная / Как в системе` with CSS variables (`--ink/--surface/--paper/--line/--hover/--accent/--warn`) and a dark palette; the choice persists in `localStorage` and Cytoscape label colours are re-applied on change. Six text pairs are ≥ 4.5:1 in both themes (table below). |
| V-24 identity | The header shows the repo path, `branch · short HEAD` (read server-side from `git rev-parse` with a `.git/HEAD` + loose-ref/`packed-refs` fallback, no new dependency), index age/stamp and the stale reason; without git it says `не git-репозиторий`. `/api/meta` gains `git`, `branch`, `head`, `stale`, `stale_reason`, `index_age_seconds` (the existing stats fields stay). |
| V-25 persistence | Per repository `localStorage` `ctxspan.view.v1:<root>`: tab, selected node, impact sort/kind/file filters, severity/direction checkboxes, hide-reviewed, cycles/holes filters, edge kinds, depth, walk limit, concealed/marked nodes, zoom/pan, repo filter, theme and onboarding state. Restored on load; the URL hash still wins when present. `#reset-view` clears the view state without touching the review progress. |
| V-26 one affected surface | `#affected-mode` switches the existing impact panel between `Изменения` and `Кого заденет`; blast is rendered through the same table (severity, direction, confidence, chain, checkboxes, grouping, filters, export/print, review progress). Severity for a blast target is derived client-side from BFS distance, incoming edge kind and confidence (same classes as `impact`); one Russian sentence `#affected-diff` explains the difference. The files form stays first-class in both modes. Blast without a selected node renders only its empty state: the table is cleared and the `источник изменения`/files block is hidden, because those belong to the impact input. |
| V-27 agent handoff | `#handoff` on the node card: a task selector (`Объясни связи` / `Что заденет изменение` / `Найди маршрут`) and `Скопировать вопрос для агента`, which copies a ready Russian prompt with the node id, `path:line` and the concrete MCP tools. `Как передать агенту` (collapsed) names `explain`, `impact`, `route_to_data`, `callers` and the matching CLI commands. Client-only: no new endpoint was needed. |
| V-28 workspace | `ctxspan visualize --workspace <yaml>` opens every repo via `MultiGraph::open_workspace` + `attach_workspace` and skips single-repo auto-indexing. `/api/meta` gains a `workspace` object (`config`, `status`, `reason`, `from_disk`, `repos[]` with name/root/package/nodes/edges/index age/commit/git identity, `links`, `links_total`). `#repo-chips` filters by repo (all / one) with counts and index age; every list/search request carries the additive `root` query param; cross-repo targets show `репо: <name>`; available cross links are drawn dashed (`edge.cross`) when both endpoints are on the canvas, otherwise `#cross-note` says honestly that cross-repo links are not loaded or that the artifact is not fresh. The note maps `missing/stale/invalid` to Russian and keeps the raw `reason` in `title`; the header counts follow the active chip (`весь workspace` when no chip is selected). |
| V-29 progress/cancel/measurement | One `AbortController` per request key: a new impact/search cancels only the previous request of the same key, while `cycles`, `hubs`, `coverage` and `meta` run side by side on boot. A task bar appears after 250 ms (`#task`, `#task-text`, `#task-cancel`) with a Russian label (`считаю impact`, `загружаю окрестность`, `догружаю цели`, …), so a replaced request never replaces the previous picture; `Отменить` aborts every active task. Layout shows `Раскладываю N узлов…`. `#speed` reports `time-to-first-target` (also on the initial `--files` impact), last request ms, last render ms and node/edge counts. |
| V-30 onboarding/legend | `#onboarding` (per repo, dismissible) with three real entries — change/impact, who-calls, holes — plus `Демо` on `fixtures/v0.10-impact/src/users.ts` (an honest note if the index does not contain it). `#legend-help` ("Обозначения") explains node/edge colours, severity rings, direction, confidence and the static-analysis caveat. |

### Contract additions

- `GET /api/meta` — additive fields: `git` (bool), `branch`, `head` (7-char short SHA), `stale`, `stale_reason`, `index_age_seconds`; per-repo identity inside the existing `graphs[]`; and, only in workspace mode, `workspace`:
  `{"config":<path>,"status":"fresh|missing|stale|invalid","reason":<string|null>,"from_disk":bool,"repos":[{"name","root","package","nodes","edges","indexed_at","index_age_seconds","commit","git","branch","head"}],"links":[CrossLink…],"links_total":N}`.
- `GET /api/neighbors?id=&depth=&kinds=&limit=` — `limit` 1–500 (default 50), 0/501 → 400.
- `GET /api/blast?id=&depth=&limit=` — `depth` 1–5 (default 3) and `limit` 1–500 (default 50); invalid values → 400.
- `GET /api/coverage?include_tests=&limit=` — `limit` 1–500 (default 50).
- `root=<repo root>` on `find`, `kinds`, `explain`, `neighbors`, `cycles`, `hubs`, `route`, `coverage`, `modules`, `blast`, `callers`, `callers-tree`, `impact`, `path`, `module-path`, `boundaries`, `open` — additive repo filter in workspace mode; empty/absent means all repos, a non-matching value returns the core filter error/`unresolved`.
- `ctxspan visualize --workspace <yaml>` — new flag; single-repo mode is unchanged.
- Not implemented: `/api/handoff`. The prompt is generated in the browser from data the card already has (`id`, `name`, `path`, `line`), so no server round-trip or contract was required.

### Measurements on this repository

`ctxspan index .` → **4 613 nodes / 9 956 edges**; `target/debug/ctxspan visualize --no-open` (index fresh, branch `main`, HEAD `4122070`):

- page: **306 581 bytes** without a change set, **340 796 bytes** with `--files crates/ctxspan-core/src/impact.rs` (both < 512 KiB; before the browser rounds 282 812 / 317 027); CSS 30 149 bytes; `cytoscape.min.js` local; no external `src="http…"`/`href="http…"`, no `@import`; inline JS parses with an ES parser.
- cold start and server-side time-to-first-target (process start → `/api/impact` with targets), HTTP via the local server (median of repeated runs; the host load varies): startup-to-URL **90 ms** plain / **130 ms** with `--files`, page 11.0 / 11.0 ms, `/api/meta` 19.5 / 18.3 ms, impact 5.4 / 5.2 ms → **TTFT 126 / 164 ms** on this repo.
- synthetic large graph (4 copies of this graph: **22 950 nodes / 49 205 edges**): startup-to-URL **336 ms**, `/api/meta` 50 ms, impact 6.9 ms, neighbors 19.3 ms, blast 21 ms → **TTFT 444 ms**.
- `/api/impact?files=fixtures/v0.10-impact/src/users.ts` (the demo): 1 file, 3 changed nodes, 3 targets (`critical 2 / low 1`), 0 unlinked; `/api/coverage` returns 7 holes (4 tables, 1 `ch_table`, 2 gql); `/api/explain` and `/api/callers-tree` are unchanged by P2.

The UI's own `#speed` measures `performance.now()` from boot to the first target and the layout call duration; a headless browser is **not available in this environment**, so browser render/layout milliseconds and the 50%-zoom visual check remain a reviewer step, not a claimed measurement.

### Browser fixes (2026-12-05)

The first browser pass over P2 found seven defects; all are client-side (`crates/ctxspan/assets/visualize.html`), no endpoint or JSON changed.

| # | Defect | Fix |
|---|--------|-----|
| 1 | Boot requests aborted each other (`/api/cycles`, `/api/hubs` → `net::ERR_ABORTED`, panels empty, `Запрос отменён.` in the header) | `activeTasks` is a `Map` keyed by the request label. `beginTask(key, label)` aborts only the previous task of the same key and marks it `replaced`; `finishTask` removes its own entry and `updateTaskBar()` hides the bar only when nothing active remains; `cancelAllTasks()` (the `Отменить` button) aborts every task and marks them `cancelledByUser`. `Запрос отменён.` is shown only for `cancelledByUser`/`replaced`, never for a parallel start. |
| 2 | The incoming hash was overwritten by the saved view during init | `boot()` snapshots `readHash()` into `hashSnapshot`, sets `initInProgress`, and `updateHash`/`pushHistory` return early while it is set. After the initial render, `applyHashState(hashSnapshot)` applies `sel/tab/fsev/fdir/sort/fkind/ffile`; the flag is reset in `finally`. `popstate` still uses `applyNavState`, so Back/Forward and P1 breadcrumbs are unchanged. |
| 3 | Blast without a node showed the impact table/counters (`3 из 3 целей`, `источник изменения: files`) | `setAffectedMode("blast")` without `selectedId` calls `renderImpactPanel(null)` and sets a blast-specific empty note; `renderImpactPanel` hides `#impact-context` and `#impact-files-block` while `blastMode` is on. Selecting a node restores the blast table. |
| 4 | Callers did not offer continuation when `omitted_by_limit > 0` | Shared `paintCallersOmitted(data)` is called by both initial loaders (`loadCallers`, `drawCallers`) and by `loadMoreCallers`; the initial load resets `callersLimit = 50` and shows `Показать ещё 50 вызывающих (не показано N)` plus `Обход не вернул N вызывающих`. |
| 5 | `time-to-first-target` stayed `—` on the initial `--files` impact | `maybeTimeToFirstTarget()` is called in `applyInitState` right after `renderImpactPanel`/`drawImpactOverlay`. |
| 6 | At 25–40% zoom node names disappeared with the edge labels | `applyZoomClasses` hides edge labels below `0.55` and node names only below `0.2`; font clamps are 64 graph units / ≥ 10 rendered px with a `0.12` floor. |
| 7 | Onboarding stayed above the node card after the first action | `dismissOnboarding()` is called from `focusNode`, `runDemo` and every example button (not only `Понятно`); the persisted flag is unchanged. |

Tests: `visualize_p2_page_markers` now also asserts `activeTasks`/`beginTask(key, label)`/`cancelAllTasks`/`updateTaskBar`, `hashSnapshot`/`initInProgress`/`applyHashState(snapshot)`/`if (initInProgress) return;`, `hideEdgeLabels`/`hideNodeLabels`, the initial `maybeTimeToFirstTarget();` and `paintCallersOmitted`. `cargo test --workspace` — 103 suites, 877 passed. Inline JS parses; every `getElementById` id resolves; no duplicate helpers; no `activeTask` references remain. Network-log, hash-value, 25%-zoom and clipboard checks still need a real browser — that acceptance pass is the reviewer step.

**Second browser pass (same day).** Two follow-ups:

- **Deep link to a node outside the current canvas.** `applyHashState` used to focus only when the node was already on the canvas, so a saved selection could survive and the next `updateHash` wrote it back. Now, when `hash.sel` is absent from the canvas, the hash branch calls `loadNeighbors(hash.sel, 1)` (same request key as the saved-view restore, so the saved request is the one aborted), and after the walk it re-applies `hash.tab` only if `selectedId` is still the deep-linked node. `selectedId` is set by `loadNeighbors` before the request, and `initInProgress` still blocks `updateHash`/`pushHistory` until `applyHashState` returns, so the incoming hash wins in the final address bar as well.
- **Onboarding after a search/`loadNeighbors` selection.** `dismissOnboarding()` now runs inside `fillCard(id)` whenever `id` is non-null, which covers autocomplete, search, saved-view restore, impact targets and `applyNeighbors` (not only `focusNode`). The per-repo key `ctxspan.onboarding.v1:<repo>` is written by the same function, so a reload keeps the card hidden; `fillCard(null)` (clearing the selection) does not dismiss it.

Verification remains static here: `visualize_p2_page_markers` asserts `loadNeighbors(hash.sel, 1)` and `if (id) dismissOnboarding();`, and the request-key/init-guard assertions above still hold. Page after the second pass: **285 993 bytes** (320 208 with `--files`), TTFT 126 / 139 ms. The final hash (`sel=…answer_json`, `tab=node`), the absent `MultiGraph.len`, the onboarding `hidden` value and the localStorage key are browser checks for the reviewer pass.

### UI/UX round 1 fixes (2026-12-05)

The product-owner browser pass found six defects; all are client-side (`visualize.html`/`visualize.css`), no endpoint or JSON changed.

| # | Defect | Fix |
|---|--------|-----|
| 1 (critical) | Route list/manual drew `canvasMode="row"`, then `fillCard` → `selectTab("node")` cleared it because `TAB_OWNS.node` did not own `row`; the start card covered the empty canvas. | `TAB_OWNS.node` now owns `row` and `path`, so a freshly drawn route survives the node-tab selection. |
| 2 (high) | Workspace with identical ids: a match/hole click called `loadNeighbors(node.id)` without `root`, so the server answered `ambiguous` again and the second candidate was deduped away by id alone. | `withRoot(url, root)` accepts an explicit repo scope; match, suggestion, hole and hub clicks pass the candidate `root`; `dedupeMatches` keys by `(root, id)`; the card keeps `node.root` and shows `репо: <name>`; explain/callers/blast/load-more resolve the root from `catalog`. |
| 3 (medium) | A late `/api/find` response re-opened the suggestion dropdown after `closeSuggest()`. | `closeSuggest()` increments `suggestState.token` and clears the debounce timer; the blur handler closes through the same function, so an in-flight or queued response cannot render into a closed list. |
| 4 (medium) | The first Esc in an open suggestion list closed it and then the document handler cleared the selected node. | The input Escape branch stops propagation only while the list is open; a second Esc (closed list) still reaches `handleEscape` and clears the selection. Enter on an active suggestion also stops propagation. |
| 5 (medium) | The stale banner showed the raw English `stale_reason`; workspace said `артефакт missing`; impact said `источник изменения: files`. | The banner has a Russian summary built from `index_age_seconds` (`Индекс устарел: 1 ч 34 мин назад. Запустите ctxspan index…`) and the raw reason in a collapsed «Подробности»; workspace status maps to `не найден/устарел/некорректен` with the raw reason in `title`; `sourceLabelRu` prints `файлы/с <ref>/…` and keeps the raw token in `title`. |
| 6 (low) | Header counters stayed aggregate after selecting a repo chip. | `paintHeaderStats()` uses `headerTotals` and the selected `workspace.repos[]` entry; no chip shows the aggregate labelled `весь workspace`, a chip shows that repo's counts and name. |

Tests: `visualize_p2_page_markers` now asserts the node tab owning `row`/`path`, the root-scoped `loadNeighbors` calls, the `(root, id)` dedupe key, the suggestion token/stopPropagation guards, the Russian banner/source helpers and `paintHeaderStats`; `visualize_workspace_meta_reports_repos` also checks that `/api/neighbors?id=…` is `ambiguous` without `root` and resolves with it, returning nodes with that root. Page after this round: **291 412 bytes** (325 627 with `--files`), TTFT 160 / 162 ms; `cargo test --workspace` — 103 suites, 877 passed.

### UI/UX round 2 fixes (2026-12-05)

The second browser pass found 11 defects; all are client-side (`visualize.html`/`visualize.css`), no endpoint or JSON changed.

| # | Defect | Fix |
|---|--------|-----|
| 7 (critical) | Boundary: `drawBoundary()` drew `canvasMode="boundary"`, then `fillCard` → `selectTab("node")` cleared it because `TAB_OWNS.node` did not own `boundary`. | `TAB_OWNS.node` owns `boundary` too, so the boundary picture survives the node-tab selection. |
| 8 (high) | Back/Forward only focused a node that was still on the canvas; otherwise the canvas stayed empty with the start card. | `applyNavState()` rebuilds the picture for the restored state: `openModule` for `modules`, `drawCycle` for `cycles`, `runRoute`/`runBoundary` for those tabs, otherwise `loadNeighbors(state.sel, 1, root)`; the history state carries `root`; the start card is suppressed whenever a node is selected. |
| 9 (high) | Workspace all-repos: route/boundary/path clicks leaked `ambiguous` (or one repo), the second copy was deduped by id, and the saved view had no `root`, so reload left an empty canvas. | `runRoute(root)`/`runBoundary(root)` take a candidate root and render `ambiguous` candidates through `showMatches(..., onPick)`; discovery suggestions dedupe by `(root, id)` and show `репо:`; path requests are scoped when both endpoints are in one repo and `missing_node` in all-repos shows a «выберите репозиторий» hint; the saved view and hash carry `root`; the start card is hidden while matches are visible. |
| 10 (high) | Workspace impact: `impactOverlay()` dropped `root`; row/card/«Показать окрестность» then issued an ambiguous request. | Overlay records carry `root`; `selectImpactTarget` calls `remember(target.node)`; `loadNeighbors` falls back to `nodeRoot(id)` before `repoFilter`; cards and the impact detail show `репо: <name>`. |
| 11 (medium) | All-repos `/api/modules` and `/api/hubs` are empty without a root, but the UI claimed «Модулей в графе нет»; the once-per-repo caches did not reset on a chip switch. | Modules/hubs show «Выберите репозиторий: …» when the aggregate is empty; `refreshRepoScoped()` resets `modulesLoaded`, `routeSuggestLoaded` and `boundarySuggestLoaded` before reloading the active tab. |
| 12 (medium) | Impact `matched_by` was printed raw, an ambiguous file was reported as «не найдено в графе», and severity labels were English. | `matchedByRu()` maps `exact/suffix/contains/directory/ambiguous/none/test_excluded`; ambiguous inputs are excluded from `unmatched_files` and shown as «уточните путь или репозиторий»; severity chips, filter labels, legend and badges use `sevLabel` (`критично/высоко/средне/низко`) with the raw token in `title`. |
| 13 (medium) | Field suggestion lists closed and cleared the selection on the first Esc; they only accepted `mousedown`, so Enter/Space did nothing. | `attachFieldSuggest` closes through a token/timer-invalidating `close()`, stops Esc propagation only while the list is open, selects through `click` (native Enter/Space on the focused button), and keeps the list open while focus is inside it. |
| 14 (low) | `ageLongRu` could print `1 ч 60 мин`. | Total minutes are computed once and carried into hours/days, so minutes stay `0…59`. |
| 15 (low) | Esc did not close `#shortcuts` but did clear the selection. | `handleEscape` closes `#shortcuts` first, then the suggestion list, then `#export-menu`, and only then walks the trail/clears the node. |
| 16 (low) | Blast with 0 targets showed the impact «укажите файлы» hint; the callers note repeated the omitted count; hole chips had no selected state. | Blast 0 targets shows «Blast не нашёл целей…»; the callers note no longer duplicates `omitted_by_limit` (only `callers_total`/`partial`) and uses sentence case; hole chips set `aria-pressed` and `is-active` from `#holes-kind`. |
| 17 (low) | A cycle click left the live region and breadcrumbs from the previous node. | `drawCycle()` sets `selectedId`, fills the card with `keepTab`, refreshes the crumbs and announces «Цикл N из M: …». |

Tests: `visualize_p2_page_markers` additionally asserts the boundary-owned canvas, the `applyNavState` rebuild branches, root-aware `runRoute`/`runBoundary`/`showMatches`, the root in the saved view/hash/`loadNeighbors`, the impact overlay/target root, the all-repos modules/hubs hints and cache resets, `matchedByRu` + Russian severity, the field-suggest guards, `ageLongRu` normalisation, the shortcuts-first Esc, the hole-chip `aria-pressed`, the blast empty state, the callers-note dedupe and the cycle announce. Page after this round: **302 144 bytes** (336 359 with `--files`), CSS 30 094, TTFT 137 / 159 ms; `cargo test --workspace` — 103 suites, 877 passed.

### UI/UX round 3 fixes (2026-12-05)

The third browser pass re-checked round 2 and found six remaining defects; all are client-side, no endpoint or JSON changed.

| # | Defect | Fix |
|---|--------|-----|
| R3-1 (high) | Back worked, but Forward was gone: the `popstate` restore called `loadNeighbors`/`selectTab`, which called `pushHistory` and truncated the forward stack. | `historyRestoring` + `historyRestoreToken` block `pushHistory` and `updateHash` for the whole (awaited) restore; `applyNavState` is `async` and the popstate handler clears the flag and sets `lastNav` in `finally`. |
| R3-2 (medium) | A repo chip switched the active tab (holes → impact, modules → node) and left the card/graph in the old repo because `nodeRoot` beat the new chip. | `refreshRepoScoped` keeps `activeTab`, passes `keepTab` to `loadNeighbors`/`runImpactFiles`/`loadBlast`, re-scopes the selected node with `rootOverride = repoFilter`, and `loadNeighbors` now prefers `rootOverride → repoFilter → nodeRoot`. |
| R3-3 (low) | Blast with 0 targets kept the impact hint «укажите файлы» on the empty canvas. | `tabHint("impact")` returns a blast sentence when `affectedMode === "blast"`; used by `clearCanvasForTab`/`updateCanvasEmptyState` and refreshed by `setAffectedMode`. |
| R3-4 (low) | Hole chips lost `aria-pressed`/`is-active` after a click. | `syncHoleChips()` reads `#holes-kind` and updates every chip from `data-kind`; it runs after render and after the chip click. |
| R3-5 (low) | `#impact-count` said «severity medium/low», the legend/help said «severity». | The filter summary reads `важность средне, низко`; legend, help, sort option, overlay card and handoff prompt use `важность`, raw tokens stay in `title`/export. |
| R3-6 (low) | All-repos boundary suggestions returned `mod:` from the first graph only. | `loadDiscoveryKinds` queries every `workspace.repos[].root` in an all-repos workspace (one request per kind per repo) and merges by `(root, id)`; a chip still scopes to one repo. |

Tests: `visualize_p2_page_markers` asserts the history guard/async restore, `keepTab` + chip re-scope, `tabHint`, `syncHoleChips`/`data-kind`, the Russian impact tokens and the per-repo discovery scopes. Page after this round: **304 802 bytes** (339 017 with `--files`), CSS 30 094, TTFT 124 / 133 ms; `cargo test --workspace` — 103 suites, 877 passed.

### UI/UX round 4 fixes (2026-12-05)

The fourth browser pass re-checked round 3 and found two remaining defects; both client-side, no endpoint or JSON changed.

| # | Defect | Fix |
|---|--------|-----|
| R4-1 (medium) | Reload/deep link `#sel=mod:…&tab=modules` lost the module graph: boot went through `applyHashState`, which loaded the node neighbourhood and then `selectTab("modules")` cleared the canvas; `openModule` was only called from `popstate`. | `applyHashState` is `async`; for `hash.tab === "modules"` it selects the tab (without history), `await openModule(hash.sel)` and sets `hashTabDone`, so the trailing `selectTab` is skipped. Boot awaits the whole restore before clearing `initInProgress`, and `openModule` announces the node count after the picture is drawn, so `#live` matches the canvas. |
| R4-2 (low) | Back from B to A left B's picture when A was merely a neighbour on B's canvas: `applyNavState` treated «узел есть на холсте» as «тот же рисунок». | `canvasAnchor` records the id the picture was drawn for (`drawGraph` root, first overlay root, `null` when empty/cleared). For `tab === "node"` the fast `focusNode` path now requires `canvasAnchor === state.sel`; module/path/cycle/overlay pictures (`canvasMode !== "neighbors" && !== "empty"`) keep the fast path, so a click inside a module or overlay is not lost. |

Tests: `visualize_p2_page_markers` asserts the awaited modules deep link (`hashTabDone`, `await openModule(hash.sel)`, module nodes remembered for the card, `return applyHashState(hashSnapshot)`), the `canvasAnchor` writes/clear and the anchor-aware `applyNavState` condition. Page after this round: **306 646 bytes** (340 861 with `--files`), CSS 30 094, TTFT 116 / 152 ms; `cargo test --workspace` — 103 suites, 877 passed.

### UI/UX round 4b fix (2026-12-05)

The regression pass after R4-1/R4-2 found one defect of the BUG-1/BUG-7 class; client-side, no contract change.

| # | Defect | Fix |
|---|--------|-----|
| R4-3 (medium) | A click on a node inside an already drawn module or cycle graph wiped the canvas: `openModule` draws `canvasMode="module-focus"`, `showModules` — `"modules"`, `drawCycle` — `"cycle"`, and none of these modes belonged to `TAB_OWNS.node`, so `focusNode → fillCard → selectTab("node")` called `clearCanvasForTab("node")`. | `TAB_OWNS.node` also owns `"module-focus"`, `"modules"` and `"cycle"`. The module/cycle tabs keep their own modes in `TAB_OWNS.modules`/`TAB_OWNS.cycles`, so switching to «Изменения»/«Путь»/«Граница»/«Дыры» still clears the canvas. |

Tests: the existing `TAB_OWNS.node` markers were updated and `visualize_p2_page_markers` additionally asserts that the node tab owns the module/cycle modes while `modules`/`cycles` keep their ownership. Page after this fix: **306 907 bytes** (341 122 with `--files`), CSS 30 094, TTFT 126 / 164 ms; `cargo test --workspace` — 103 suites, 877 passed.

**Browser acceptance (2026-12-06).** Rounds 1–4b (26 defects) were re-run on the final build in the in-app browser: module 19/78 → click a node → 19/78, overview 50/120 → click → 50/120, cycle 20/36 → click → 20/36, switching tabs still clears, module → node → Back → Forward keeps 19/78; reload/deep link `#sel=mod:…&tab=modules` → 19/78 with a matching live region; `MultiGraph.len` 50/82 → `MultiGraph.impact` 9/13 → Back → 50/82 → Forward → 9/13; the round-3 set and the user repro (`GET /api/deep` 4/3, no start card) are green; console 0 errors on the default, `--files` and workspace servers. No remaining defects.

### «Диагностика» open by default (2026-12-06)

Owner request after the acceptance: the diagnostic collapser should be open on first load. Client-side only.

- Markup: `<details id="diag-tabs" class="diag-tabs" open>`.
- `selectTab()` opens the disclosure for a diagnostic tab (`if (diagActive) diag.open = true;`) but no longer force-closes it on «Обзор»/«Изменения». A manual collapse therefore survives switching between the two overview tabs.
- The `toggle` guard that re-opened a collapsed panel while a diagnostic tab was active is removed: the summary now always collapses, which matters because it was the one state where the control did nothing. The active diagnostic panel stays visible; the summary keeps `Диагностика: <name>`.
- CSS: `.diag-tabs:not([open]) .diag-row { display: none; }`. The author `display: flex` on `.diag-row` overrode the browser's own hiding of a closed `<details>`, so before this change a «collapsed» panel still showed the tab row; now the collapse really hides it.
- Onboarding «Где дыры» and `#tab=holes|modules|…` deep links still open the panel because they go through `selectTab()`; the collapsed state is not persisted across reload (first load is always open).

Tests: `visualize_p2_page_markers` asserts the `open` attribute, the conditional open, the absence of `diag.open = diagActive` and of the reopen guard, and the `:not([open])` CSS rule. Page **306 581 bytes** (340 796 with `--files crates/ctxspan-core/src/impact.rs`), CSS 30 149; `cargo test --workspace` — 103 suites, 877 passed.

**Browser check.** Default, `--files` and workspace servers: open on first load; stays open after «Обзор»/«Изменения»; collapses on the summary and reopens; an open panel stays open after a diagnostic tab is chosen; a collapse followed by `#tab=holes`/`#tab=modules` or onboarding «Где дыры» reopens it; console 0 errors.


### Contrast (WCAG 2.1, ≥ 4.5:1)

| Pair | Light | Dark |
|------|-------|------|
| body text (`--ink`) on page (`--paper`) | 15.07 | 14.51 |
| secondary text (`--muted`) on page | 6.17 | 9.56 |
| link/active (`--accent`) on surface | 8.66 | 7.32 |
| warning (`--warn`, omitted/cancel) on page | 8.31 | 11.04 |
| severity `critical` on card | 6.26 | 7.76 |
| selected tab text on `--accent` | 8.66 | 8.49 |

Also fixed: `sev-medium` is `#a34a07` in light (5.68 on card) and gets a dark counterpart; the zero-count chip uses `--muted`.

### Tests

`crates/ctxspan/tests/visualize.rs` grew from 22 to **27** tests:

- `visualize_p2_page_markers` — every P2 marker (skip link, live region, theme, shortcuts, legend, repo chips/identity, task bar, speed, onboarding, handoff, affected mode, walk limit, all load-more buttons, cross-note, reset view), every new helper, `AbortController` wiring, `prefers-color-scheme`, tab arrows, size < 512 KiB; the CSS contains the dark palette, variables, skip link, focus rings and the new components.
- `visualize_meta_git_identity` — a real git repo on branch `p2-branch`: `git: true`, exact branch, 7-char HEAD, freshness fields additive.
- `visualize_meta_without_git` — `git: false`, `branch`/`head` null.
- `visualize_p2_pagination_and_root_filter` — `neighbors?limit=1` caps the page and reports `omitted_by_limit`, `limit=0` → 400, `coverage?limit=1`, `blast?limit=1`, and `find?root=<repo>` keeps the matching repo.
- `visualize_workspace_meta_reports_repos` — two indexed repos in a real workspace yaml: `workspace.repos` has both names with non-zero node counts, an honest `status`, `links_total`, and the page has the repo-chip container.

`cargo test --workspace` — **103 suites, 877 passed, 0 failed**. Inline JS parsed; all `getElementById` ids resolve; no duplicate helper declarations.

Not changed: `docs/VISUALIZE_REVIEW_2026-12-05.md` and `crates/ctxspan-core/src/explain.rs`. No commit, no version bump.
