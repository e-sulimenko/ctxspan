# Visualize product review — 2026-12-05

> **Scope:** `ctxspan visualize` (slices 1–3) as a product for humans.
> **Verdict:** the capability is valuable, the current mode is a graph debugger, not a tool a target user will open twice.
> **Status:** review only; no code changed. Backlog items `V-01…V-30` are proposals, not commitments.

Reviewed on the repository graph (4,588 nodes / 9,893 edges) and on `visualize --files crates/ctxspan-core/src/impact.rs`, in a browser at 1000×700. Code: `crates/ctxspan/assets/visualize.html`, `crates/ctxspan/src/visualize.rs`; contract: [VISUALIZE.md](VISUALIZE.md).

---

## 1. Who the page is for

| User | Question they bring | What they need in the first 10 seconds |
|---|---|---|
| Developer before a PR | "What does my diff touch?" | A ranked list of targets, the files, and a way to open them |
| Reviewer / tech lead | "Is this PR safe to merge?" | Severity summary, top-3 things to check, shareable evidence |
| New team member / architect | "How does a request reach the DB?" | A guided route → handler → table chain, not a name field |
| Maintainer | "Why is this edge missing?" | Provenance, blind spots, coverage holes |

The graph is a means, not the answer. Today the page asks the user to operate Cytoscape; these users want to answer a question about their change.

---

## 2. What already works

- Local, zero-install page; no network, no separate frontend build.
- The backend answers are strong: `impact`, `blast_radius`, `path`, `callers`, `route_to_data`, `coverage`, `boundaries`, `cycles`.
- Honest caveats: `advisory`, `omitted_by_limit`, "no static calls" instead of "unused".
- Node card with path/line, incoming/outgoing relations, "open file", "its module", "who calls".
- Impact overlay distinguishes `dependent` vs `effect` by ring style and severity by colour.
- State in the URL hash; refresh keeps the view.

The problem is not the graph engine. It is the product surface around it.

---

## 3. Findings

### P0 — blocks the first useful answer

**V-01. No first screen: eight equal tabs over an empty canvas.**
The page opens with "Найдите имя или откройте цикл, модули, путь." and eight tabs (`Узел`, `Изменения`, `Циклы`, `Модули`, `Хабы`, `Путь`, `Дыры`, `Граница`). Nothing says "start with your diff" or "start with a route". There is no repo name, branch, HEAD or index age in the header; only `4 588 узлов · 9 893 ребра`.
→ Landing must offer two entry points (a change set / a symbol or route), show the repo and index freshness, and hide diagnostics behind one secondary entry.

**V-02. The primary job is buried third.**
"Изменения" is the third tab. `ctxspan visualize --files …` opens on it, but plain `visualize` does not say that the mode exists.
→ Make "Review" the primary mode when a change set is present, and a visible "Review a change" action when it is absent.

**V-03. The impact panel leads with noise.**
For one changed file the panel starts with 31 lines `Без статических связей: fn:… — no static edges were extracted for this symbol.` before the 18 targets; the ranked list is below the fold. The prefix is Russian, the reason is English.
→ Show the ranked list first; collapse unlinked seeds into one line ("31 seeds without static edges — details"), keep the full text behind a disclosure.

**V-04. Selecting a target zooms *out*.**
Opening the impact view fits to ~24%; clicking a target re-fits all elements and drops to ~14%, turning the picture into a dot cluster. The selected target is not focused or centred.
→ Zoom to the target and its `via` chain (fit those nodes only), keep the rest as dimmed context, provide "fit all" as an explicit action.

**V-05. The graph is a hairball, not an explanation.**
A depth-2 neighbourhood of one function draws 75 edges and 454 omitted nodes ("Обход не вернул 454 узла"). Labels are unreadable at 29–67%; there is no clustering, no semantic zoom (hide labels / show counts), no minimap, no fit button.
→ Default to the chain that answers the question; aggregate nodes beyond a threshold by file/module/kind; labels only above a zoom level; explicit "expand one hop" and "load more".

**V-06. Dead controls and unexplained empty states.**
"Пересчитать по файлам" is clickable without a change set and does nothing. "Модули" and "Граница" open empty forms that require an exact id (`mod:…`, `pkg:…`); there is no list or autocomplete. "Кого заденет" on a leaf function zooms to 500% and shows one giant circle.
→ Disable with a reason or replace with a picker; never show a control that cannot act. Handle degenerate results (1 node) with a sentence, not a 500% circle.

**V-07. The canvas and the panel disagree.**
Switching tabs leaves the previous graph on the canvas; the "Модули" tab shows forms over a function neighbourhood. The node card still lists old search matches above the selected node. After "Кого заденет" the older drawing stays until the response arrives, then collapses.
→ Each tab owns its canvas state (or clears it); clear search results when a node is selected; show a loading state on the canvas.

**V-08. Mixed language on one screen.**
Chrome is Russian, server `note`/`reason`/`advisory` are English (`Static cycles only. An empty list does not prove…`), docs are English.
→ Pick one UI language and localize all strings, including server notes shown in the panel; or expose `--lang`.

### P1 — core workflow

**V-09. No ranked review surface.**
The targets are a vertical list of verbose buttons: `средне GraphSession.impact crates/…:203 · расстояние 1 · зависит от изменения · вызов`. There is no table, no sort, no grouping by file/kind/severity, no counts per file, no confidence per target.
→ A compact table grouped by file: severity badge, node, kind, distance, edge, confidence; sort severity-first; filters by severity, direction, kind, file.

**V-10. No review progress.**
A reviewer cannot mark a target as checked, hide reviewed items, or see "3 of 18 reviewed".
→ Checkbox per target, progress counter, "hide reviewed", export the review state.

**V-11. No context around the change set.**
The panel shows "изменено: 1 файл … · узлов: 110 · целей: 18" but not which file, not the git ref, not the diff, not `unmatched_files` at the top. "Узлов: 110" reads like canvas nodes; it is `changed`.
→ Show the changed files, the ref (`--since`/`--files`), matched/unmatched counts, and label the numbers explicitly.

**V-12. Search is a blind box.**
Typing a name returns a flat list of matches with duplicates (`impact` three times), no grouping by kind, no autocomplete, no recent items, no "best match" explanation. The canvas stays empty while results sit in the sidebar under a stale empty-state message.
→ Autocomplete over `find` (debounced), group by kind, mark exact matches, Enter opens the top hit, recent history.

**V-13. Discovery by exact id only.**
Modules, boundaries, path and route forms require ids the user does not know (`mod:crate::x`, `pkg:…`, `route:POST /api/users`). No browse, no suggestions, no examples.
→ Every form gets suggestions from the graph; "Modules" lists top modules, "Boundaries" lists packages, "Path" pre-fills the selected node.

**V-14. Hubs are truncated and unsortable.**
Labels read `CheckBuilde…`, `MultiGraph.l…`; two columns of 20; no search, no module grouping.
→ Full names on hover/expand, search, group by module, show in/out degree and a jump to the node.

**V-15. Cycles are a wall of recursion.**
The list is dominated by `· рекурсия` entries and long chains; "Связи в нескольких циклах" is useful but buried; no paging, no "hide recursion", no sort by impact.
→ Default filters (hide self-recursion, min length), group by shared edge, page or virtualize, show the edge that breaks the most cycles first.

**V-16. Holes lack product framing.**
A flat list of fixture tables (`extra`, `users`, `orders`…) with no counts, no kind filter, no "hide tests/fixtures", no explanation of what a hole means for the change.
→ Counts and filters at the top, group by kind, hide test/fixture paths by default, link to the route or table.

**V-17. The node card is a dead end.**
No copy id/path, no "why this edge" (provenance/blind spots) inline, no confidence per relation, no "open in editor" fallback if the editor is not detected. "Открыть файл" depends on an external handler and reports only a status line.
→ Copy buttons, provenance tooltip, confidence, configurable editor command, visible "copy path" fallback.

**V-18. The path/callers result is a picture, not an answer.**
The path tab returns a row of nodes; the answer "A → B → C with kinds and files" is not readable as a list; callers are limited to 1–2 hops.
→ Show a textual chain (`A —CALLS→ B —READS→ C`) with files and confidence next to the drawing; allow depth 3+ with a cap.

**V-19. No share/export.**
No PNG/SVG, no markdown report, no "copy link to this view" button (the hash exists but is not discoverable), no print stylesheet.
→ Export menu (PNG/SVG/Markdown), "copy link" in the header, stable hash for tab/selection/filters.

**V-20. No history or breadcrumbs.**
Clicking through nodes replaces the view; there is no back/forward, no "you are here" trail (`module → function → caller`).
→ Breadcrumb + browser-history integration; Esc/Back returns to the previous selection.

### P2 — scale, polish, accessibility

**V-21. Hard 50-node cap with no continuation.**
"Обход не вернул 454 узла" is a footer sentence with no action.
→ "Load 50 more", "show top by degree", or automatic aggregation; state the cap in the control that sets it.

**V-22. No keyboard or screen-reader path through the graph.**
Canvas has no focusable nodes; tabs lack arrow-key navigation; there are no shortcuts (`/` search, `f` fit, `Esc` clear).
→ Keyboard model, focus ring, ARIA live region for selection, shortcuts, skip link to the panel.

**V-23. Contrast and typography at low zoom.**
Edge labels are 8–9 px, low contrast; node labels collide; dark mode is absent.
→ Semantic zoom, minimum label size, outline/halo, dark theme.

**V-24. Repository identity is missing.**
Only node/edge counts; with several checkouts the user cannot tell which repo/branch is drawn.
→ Repo path, branch/HEAD, index time, `stale` reason in the header.

**V-25. No session persistence.**
Filters, hidden nodes, marking and review progress reset on reload (hash covers only part).
→ Persist per-repo view state (localStorage) or extend the hash.

**V-26. Impact and blast are two different worlds.**
"Изменения" has severity/direction; "Кого заденет" draws an unranked incoming walk and hides the file form until that mode.
→ One "affected" surface: same severity/ranking for both; the file list is a first-class control.

**V-27. No link from the graph back to the agent.**
A human sees a node and wants "explain this" / "what breaks if I change this" from the MCP agent, but the page cannot hand off the id/question.
→ "Copy id", "Copy question for the agent", and a documented handoff; optionally a local MCP call later.

**V-28. No multi-repo view.**
CLI supports `--workspace`, the page does not; for monorepos the most valuable edge (FE → BE) is invisible.
→ Out of scope until single-repo UX is fixed; then a workspace toggle.

**V-29. Large-graph performance is unmeasured in the UI.**
No budget/progress for layout on 10k+ edges; no cancellation for slow requests.
→ Show progress/cancel; measure time-to-first-target on the 3.6k/25k graphs.

**V-30. No onboarding or sample.**
No "try the bundled fixture" path, no legend, no help. The docs explain more than the page.
→ A first-run card with 3 example questions and a bundled demo; an in-page legend.

---

## 4. Proposed product shape

Two modes and one drawer, instead of eight peers:

1. **Review (primary).** Opened by `--files/--since/…` or "Review a change".
   - Left: changed files, matched/unmatched, diff summary.
   - Center: ranked target table grouped by file/kind, severity badges, review checkboxes.
   - Right: selected target → chain (`seed → … → target`) + node card.
   - Graph is a toggle, not the default; when on, it shows the selected chain with dimmed context.
2. **Explore.** Search with autocomplete, node card, one-hop expand, route → data, path, callers.
   - Breadcrumbs and back/forward; "expand one hop" instead of re-layout.
3. **Insights (drawer).** Cycles, hubs, holes, boundaries as tables with counts and filters.
   - Only here does the graph become a diagnostic picture.

Default flow for the reviewer: open → see "top 3 to check" → open target → read chain → open file → mark reviewed → copy link/report.

## 5. Backlog (proposed order)

| ID | Change | Why | Effort |
|---|---|---|---|
| V-01 | Landing with two entry points + repo/index header | first 10 seconds | S |
| V-04 | Fit to selected chain, not all elements | removes the 14% dot cluster | S |
| V-03 | Targets first, unlinked collapsed | the answer must be above the fold | S |
| V-09 | Ranked target table, group/filter/sort | the core review surface | M |
| V-06 | Disable dead controls, handle 1-node results | trust | S |
| V-07 | Tab owns canvas state; clear stale lists | coherence | S |
| V-12 | Search autocomplete + grouping | discovery without ids | M |
| V-13 | Suggestions for modules/boundaries/path | same | M |
| V-10 | Review checkboxes + progress | reviewer workflow | M |
| V-11 | Changed files/ref/unmatched at the top | context | S |
| V-05 | Aggregation, semantic zoom, fit button | legibility at scale | L |
| V-19 | Copy link + PNG/SVG/Markdown export | sharing evidence | M |
| V-15 | Cycles filters/paging | noise | M |
| V-16 | Holes counts/filters/hide fixtures | noise | S |
| V-14 | Hubs full names/search | usability | S |
| V-17 | Card copy/provenance/editor fallback | daily use | S |
| V-18 | Textual chain + depth 3 | answer, not picture | M |
| V-20 | Breadcrumbs/back | orientation | M |
| V-08 | One UI language | consistency | M |
| V-22 | Keyboard/ARIA | accessibility | M |
| V-21 | Load more/aggregate | scale | M |
| V-24 | Repo identity | trust | S |
| V-25 | Persist view state | repeat use | S |
| V-26 | Unify impact and blast | conceptual clarity | M |
| V-23 | Semantic zoom, dark mode | polish | M |
| V-27 | Agent handoff | workflow | S |
| V-29 | Progress/cancel + measurement | scale | M |
| V-30 | First-run examples/legend | onboarding | S |
| V-28 | Workspace view | later | L |

## 6. Metrics

- Time from `visualize` to the first actionable target (target: < 10 s).
- Share of sessions that open a file from the card (target: > 30%).
- Share of targets marked reviewed per session.
- Repeat usage per developer per week.
- Views that start from a change set vs a search (target: change set majority).

## 7. Do not build

- A canvas of the whole repository; it does not answer a question.
- Merging several `graph.db` files on one drawing before the single-repo UX works.
- More diagnostic tabs. Fewer surfaces, better questions.
- A second visual language for `blast_radius`; unify it with impact.

---

**One-line verdict:** keep the engine, rebuild the surface around the reviewer's question: a ranked, reviewable list first, a focused chain second, the graph as supporting evidence — not the other way round.
