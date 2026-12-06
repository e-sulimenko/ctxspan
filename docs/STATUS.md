# Status — ctxspan

> **Living document.** Update at the end of every development session (by a human or an agent).  
> Entry point for AI: [AGENTS.md](../AGENTS.md).

**Updated:** 2026-12-06  
**Current version:** v0.10.0 (product-review fixes P-18…P-36, P-37 / ADR-034, P-38 / ADR-035 and the v0.10.3 route-extraction quality pass are in the working tree; release v0.10.1 is not tagged)
**Phase:** v0.10 — impact vertical slice per [PRODUCT_BACKLOG.md](PRODUCT_BACKLOG.md): P-01…P-11 closed (P-11 is a spike with NO-GO), P-13, P-14, P-16, then the product-review follow-up P-18…P-36, the P-37 GraphQL root-operation contract, P-38 field-level `gql` + CRUD→collection and the v0.10.3 route-extraction quality pass (pipeline-manager 14/14 routes, dmp-backend 56). Before it, v0.9.6 — `boundaries` pagination; v0.9–v0.9.5 — usage reports v1–v6. [V0.8.md](V0.8.md) closed 2026-08-31 — live large stacks. v0.7 [closed](V0.7.md): **READY FOR PRODUCTION.**

---

## Done

### Route extraction quality: missing Express/NestJS routes + a complete «Путь» list — 2026-12-06 (working tree, v0.10.3)

Owner report: «нет всех квери или мутаций из dmp-backend, нет всех http ручек в pipeline-manager». The `gql` side was already correct after the re-index (404 = 125 + 274 + 5), but the page showed a 24-row sample, and two extractors silently dropped real routes.

- [x] **NestJS: a comment broke the decorator stack** — `pending_decorators` was cleared on every non-`decorator` class-body child, and a `comment` is a child. `@Post('/pipelines')` … `// @TODO` … `@ApiOkResponse()` … `method()` therefore looked like a method with no HTTP decorator. pipeline-manager: **11/14 routes** before, **14/14** now (`POST /api/v1/pipelines`, `/nrt-pipelines`, `/nrt-pipelines/create-base-context` came back). Test `decorator_stack_with_comments_still_emits_route`
- [x] **Express: an unresolved handler hid the endpoint** — the extractor `continue`d when the handler fn was not found, so a factory handler (`getScriptArchive(TYPES.VCS)`) or an unknown controller method deleted the route. Now the route node is always emitted; `HANDLES` appears only when the handler resolves, and `coverage` reports `route_without_handles`. Test `unresolved_handler_keeps_the_route_without_handles`
- [x] **Express: `router.all(...)` is a route** — `ALL` was not in `HTTP_METHODS` (dmp-backend `/auth/datalab/vm/check-request`). Test `all_method_and_unresolved_factory_handler_keep_the_route`
- [x] **Express: handlers through imports** — a named import used to fall back to a global fn-name lookup, so two modules exporting `downloadLog` made `route:GET /pipeline/jobs/:id/ddm-session-logs` disappear. Resolution now goes through `facts.named_imports` / `default_imports` first; `controller.method` resolves through the object's import. Tests `named_import_beats_an_ambiguous_global_name`, `controller_object_method_resolves_through_the_import`, `named_import_object_method_resolves`
- [x] **TypeScript: object shorthand methods become `fn` nodes** — `export const systemSettingsController = { async getSystemSettings() {} }` and `module.exports = { async getConfig() {} }` produced no `fn` (only `key: value` pairs were handled; the first `async` member is even nested in a tree-sitter `ERROR` node). Without them the controller routes had no `HANDLES` target. Tests `exported_object_shorthand_methods_become_functions`, `exported_const_object_methods_are_qualified`
- [x] **«Путь» shows everything** — the balanced 6/6/6/6 sample is gone. The list renders all ids the server knows (routes + 2-segment operations + nested fields), grouped with counts (`Маршруты — 56`, `Query — 195`, `Mutation — 197`, `Subscription — 12`), nested fields indented, scrollable (`max-height: 42vh`), and the filter returns every match (`найдено 6` for `Query.job`). On the fresh dmp-backend copy: **460 rows** behind a 211-px viewport, 0 console errors.
- **Measured (fresh `/tmp` copies):** pipeline-manager **14/14** route decorators; dmp-backend routes **48 → 56**, of which **55 have `HANDLES`** (the one factory handler is an honest `no_handler` hole), `gql` still **404 / 125 roots**; `fn` nodes **3720 → 4115** (object-method controllers).
- `cargo fmt --all --check` clean; `cargo test --workspace --no-fail-fast` **963 passed / 105 suites / 0 failed** (+7 tests). No commit, no version bump.

### GraphQL field-level `gql` nodes + P-38 — 2026-12-06 (working tree, ADR-035)

ADR-034 fixed the client contract but left a CRUD namespace without a data path: after P-37 `Query.account` had `RESOLVES → commonResolve` and ended at `no_data`, and «which resolver implements `order.list`» had no node to answer it. ADR-035 puts the fields the mixin builds **under** the unchanged root and binds generated CRUD to the service model.

- [x] **Nested `gql` nodes** — `gql:<Type>.<root>.<field>` and `...<container>.<field>`; root ids/edges byte-identical; `CONTAINS` (0.90) parent → child, `DEFINES` (0.85) from the declaring file, precise `RESOLVES` per leaf; a literal `namespace`/`scope` container is a node (`Mutation.audienceQuery.advertiser`). Only the names the mixin creates: picked queries `{get, list, getDistinctByRegex}`, all six picked mutations, explicit `extensions`, `...require`/local `...obj` spreads (barrels followed); unknown picks/namespace/scope → no children/container (false negative); extension wins over generated on a name clash; a container level is a node, return-type fields are never promoted.
- [x] **P-38** — a generated leaf → `collection:<Model>` `READS`/`WRITES` from `super('<Lit>')` (0.85) / `super(Model.modelName)` (0.75) / `this._model = mongoose.model` (0.85) or a guarded factory by name equality (0.85) / model literal (0.80); no proof → `no_data`; `RESOLVES` to the service method only when the class **declares** it (0.85); no `collection:` node invented. `explain` says «the operation reads/writes this collection».
- [x] **Core** — coverage/`no_resolver` root-only; a nested `impact`/`route_to_data` seed falls through to `no_data`/`external`; `route_to_data` on a 2-segment root follows its `gql` descendants through `CONTAINS` (identity hop, depth ≤ 3) and merges their walks, so a root is not `no_data` while its fields reach data; workspace nested `gql` is a server candidate (RESOLVES + READS/WRITES), only a 2-segment id without RESOLVES is a client site; `span` drops nested `gql` when a concrete candidate exists; `/api/kinds` discovery ceiling 2000 (404 ids returned, 2001 → 400); page lists roots first.
- [x] **Tests** — 18 extractor unit tests + core (`is_root_gql_id`, root-only coverage, nested `no_data`, impact→collection, root-only unlinked, workspace server role, span flood control, explain text); fixtures/goldens `v0.10.2-graphql-nested` / `v0.10.2-gql-crud`; E2E `v0102_graphql_nested` (7); `v0101` root test reads `GraphStore` (2-segment subset); `index_parallel` runs both fixtures. No existing golden changed.
- **dmp-backend (fresh copy, `resolvers.map.json` oracle)**: `gql` **404** = 125 (2-seg) + 274 (3-seg) + 5 (4-seg); leaf projection **325** == oracle, missing 0 / phantom 0; containers 79; two-segment **125 = Query 61 / Mutation 52 / Subscription 12**; `gql_without_resolves 0`; `route-to-data gql:Query.job.list` → `ok` + `collection:Job` + `JobService.list`; P-38 **64 / 113** (10 explicit-service + 54 factory name equality; rules 2/5 implemented, unexercised on dmp); jobs 1 ≡ 4 (32 603 canonical rows); `/api/kinds?kinds=gql&limit=2000` → **404** ids.
- **dmp-frontend (fresh copy)**: workspace match **114 / 115** (≥ 104/107 reference), subscriptions **10/10**, `client_operations 114`, 0 holes.
- `cargo fmt --all --check` clean; `cargo test --workspace --no-fail-fast` **956 passed / 105 suites / 0 failed** (`ctxspan-extract-graphql` 71, `ctxspan-core` 214, E2E `v0102_graphql_nested` 7). Working tree only, no commit, no version bump.
- **Independent tester (fresh re-derivation, `/tmp/opencode/p38/TEST_REPORT.md`) — PASS, no release blockers**: 3/3 full workspace runs green, the developer's one-off failure did not reproduce; dmp-backend 404/325/79/125 (61/52/12) re-measured with its own script, root ids and node rows byte-identical to the pre-change graph, **0 root edges removed** (the 274 added are exactly `CONTAINS`), non-`gql` nodes identical, 0 dangling collections, 0 `RESOLVES` into `CrudService.*`, jobs 1 ≡ 4 (32 603 canonical rows), FE 114/115 + 10/10; docs/ADR numbers verified. Follow-ups from the review, done in the same tree: a new unit test locking D-4 (`p38_shared_crud_methods_are_never_resolve_targets`) and two doc fixes (`NODE_IDS` depth is 4 segments = 3 dots, `GOLDEN_GRAPH` spread description). A post-review addition makes `route_to_data` on a 2-segment root follow its fields through `CONTAINS` (the client calls the root: `Query.job` must not be `no_data` while `Query.job.list` reads `collection:Job`); the tester's re-check found one defect there — dangling `CONTAINS` edges when the node limit skipped a child (5 roots, 88 edges) — fixed by keeping only edges whose child is in the subgraph and by honouring an explicit `--edge-kind` filter; re-verified: **125/125 roots** with no edge outside the subgraph, max 50 nodes, suite green. [ADR-035](KNOWLEDGE_BASE.md#adr-035-field-level-gql-nodes-under-a-root--p-38-generated-crud--collection), [P-38](PRODUCT_BACKLOG.md), [EXTRACTORS.md](EXTRACTORS.md), [NODE_IDS.md](NODE_IDS.md), [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md).

### Stale graph after an extractor upgrade + hidden `Query` operations — 2026-12-06 (working tree)

Owner report after accepting P-37: after `ctxspan index` on the live `dmp-backend` the graph still had the old 140 `gql` ids, and the `Путь` tab listed no `Query` operation. Two independent defects.

- [x] **Incremental index trusted file hashes only** — an upgraded binary skipped all 1684 unchanged files (`Indexed 0 files (skipped 1684)`) and kept the old nodes/edges, because nothing recorded *which extractor code* produced the graph. Reproduced on a copy of the live graph with the new binary: still 140 `gql`, 88 `Mutation` roots, 0 subscriptions. `crates/ctxspan-core/build.rs` now hashes every `crates/ctxspan*/src/**/*.rs` file (FNV-1a over sorted paths, no new deps) into `CTXSPAN_EXTRACTOR_FP`; the indexer stores it as `meta.extractor_fingerprint` and forces a full rebuild when a binary with a different fingerprint runs, printing `note: extractor code changed since the last index`. A brand-new graph does not print the note; `--force`/`--incremental` semantics are unchanged; a partial run does not advance the fingerprint. Tests: `index_records_extractor_fingerprint`, `changed_extractor_fingerprint_forces_full_rebuild`
- [x] **`Путь` discovery list capped at 20 ids sorted by id** — `/api/kinds` returns `ORDER BY id`, and the page requested one page of 20 for `route`+`gql`; with 125 operations every visible id was `gql:Mutation.*`, so `Query` looked absent. The page now loads `route` and `gql` up to 500, shows a balanced sample (6 routes, 6 Query, 6 Mutation, 6 Subscription), filters by the text field (`renderRouteSuggestions`, case-insensitive id/name), and shows `показано N из M — начните вводить id` (`#route-count`). Verified in the browser on the fresh `dmp-backend` copy: 24 rows = 6+6+6+6, typing `Query.account` → 1 row, 0 console errors; page-marker test covers the groups and the `limit=500` request
- **Live repo repaired with the same binary**: `dmp-backend` re-indexed → `8358 nodes / 23134 edges`, `gql` **125 = Query 61 / Mutation 52 / Subscription 12**, phantom 0, missing 0, 12 subscriptions, fingerprint written; the installed `~/.local/bin/ctxspan` was updated to the same build
- `cargo test --workspace --no-fail-fast` — **921 passed / 104 suites / 0 failed** (`index_parallel` stderr assertion updated by keeping the note off a fresh graph); fmt clean; working tree only, no commit, no version bump

### GraphQL root operations — P-37 / ADR-034 — 2026-12-06 (working tree)

`gql` identity was wrong on namespaced schemas: `queryMixin`/`mutationsMixin` return `{[typeNameLower]: {fields}}`, and the extractor published the nested `extensions` as root fields. On dmp-backend that produced 106 phantom ids, lost 91 real roots and all 12 subscriptions, and matched only 30/107 frontend client operations. The contract is now **root operation field only**; nested resolvers attach with `RESOLVES`.

- [x] **Root node** — one `gql:<Type>.<root>` per namespace (`gql:Query.order`, `gql:Mutation.account`, `gql:Subscription.job`); `commonResolve` and every explicit `extensions` resolver attach with `RESOLVES` 0.90; extensions are never roots
- [x] **Namespace name** — `scope` (queryMixin only) → `customTypeName` → inline `new *ObjectType({name})` → guarded inline factory → identifier → `type_names` → import/default-export delegation/barrels (`export *`, named, `module.exports = require`; visited set) → **T6′**: a factory may name the root only when its first parameter provably flows into a GraphQL object-type `name:`; otherwise the module emits **nothing** (false negative over false positive)
- [x] **Computed keys** — enum/const tables resolve `[SUBSCRIPTIONS.JOB]` → `gql:Subscription.job` (12/12 subscriptions); a named `subscribe` filter attaches with `RESOLVES` 0.70 (`withFilter`/inline arrow without a name → no edge, documented)
- [x] **Client alias** — `result: project { … }` produces `gql:Query.project`; the alias text is not stored anywhere
- [x] **Docs/contracts** — [ADR-034](KNOWLEDGE_BASE.md#adr-034-graphql-gql-nodes-are-root-operations-nested-resolvers-are-attached-not-promoted-p-37), [P-37](PRODUCT_BACKLOG.md#p-37-graphql-schema-root-operations-not-flattened-fields), [EXTRACTORS.md](EXTRACTORS.md), [NODE_IDS.md](NODE_IDS.md), [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md); P-38 (generated CRUD bindings) is a parking-lot follow-up
- **dmp-backend, fresh copy** (`resolvers.map.json` oracle, root = first two path segments): `gql` **140 → 125** = Query **61** / Mutation **52** / Subscription **12**; phantom **106 → 0**; missing **91 → 0**; 12/12 subscriptions carry `RESOLVES` 0.70; `gql_without_resolves` 0; `gql` ids are exactly `Type.field` (no 3-segment ids, no new kind)
- **dmp-frontend** (read-only old graph + freshly indexed copy): client ↔ backend match **30 → 104/107** on the reference set; fresh extraction gives **114/115** (only the pre-existing `gql:Query.const` false positive remains); subscriptions **10/10**; `Query.result`/`Mutation.result` gone, 10 real operations restored
- **Data paths are preserved where they were real**: old 76/140 → new 23/125 roots reach data ≤3 hops; of the 34 shared roots, all 7 that had a data path still have it through `RESOLVES`, and **no client-facing operation lost a data path**. The 102 `no_data` roots are 70 external (auth-service/MDA), 14 CRUD-only namespaces (P-38), 12 event-driven subscriptions (documented, not a hole), 4 deeper than 3 hops and 2 static-catalog resolvers without CALLS.
- Tests: `cargo fmt --all --check` clean; `cargo test --workspace --no-fail-fast` — **919 passed / 104 suites / 0 failed** (baseline 877/103); `ctxspan-extract-graphql` 52 (18 new), `ctxspan-extract-ts` 82 (alias C1–C5), E2E `v0101_graphql` 5 with two new goldens (`v0.10.1-graphql-roots`, `v0.10.1-gql-alias`); no existing golden changed; jobs 1 vs 4 on dmp-backend identical (8358 nodes / 23134 edges)
- Independent tester reproduced every number and, after the D-1/D-2 doc fixes, verdict **PASS**; working tree only, no commit, no version bump

### Per-host release build scripts — 2026-12-06 (working tree)

The one macOS-only `scripts/build-binaries.sh` blocked a build from WSL/Linux: it exited at the first `uname -s` check. Split by host, with the host in the file name.

- [x] **Three entry points** — `scripts/build-binaries-macos.sh` (host macOS: all five files, unchanged behaviour), `scripts/build-binaries-ubuntu.sh` (host Ubuntu/Linux: `linux-x86_64`, `linux-aarch64` via cargo-zigbuild against glibc 2.35, `windows-x86_64` via mingw), `scripts/build-binaries-windows.ps1` (host Windows: the MSVC `windows-x86_64.exe`)
- [x] **Host note in the name and in the header** — each file starts with `# Host: <os>` and names the scripts for the other hosts; the lib refuses to start on the wrong host and says which script to use
- [x] **Shared body** — `scripts/lib/build-binaries.sh` (bash 3.2, no `mapfile`/`declare -A`): target table, argument matching, pinned Zig 0.15.2, `copy_bin`, `otool` minos check, `dist/README.txt`
- [x] **`dist/README.txt` is per run** — it lists only the files just built plus the building host, instead of always describing all five
- [x] **References updated** — `.github/workflows/release.yml` (unix job), `README.md`, `docs/INSTALL.md`, `docs/CONFIG.md`
- Checked: `bash -n` on the three bash files; on Ubuntu 24.04 (WSL2) `./scripts/build-binaries-ubuntu.sh` exits 0 and writes the three files (`ctxspan-linux-x86_64` runs as 0.10.0, max `GLIBC_2.34`; `ctxspan-linux-aarch64` is aarch64 ELF; `ctxspan-windows-x86_64.exe` is PE32+), `./scripts/build-binaries-macos.sh` on Linux fails with the host message, `linux-riscv64`/`macos-aarch64` are rejected with the list of targets this host builds, and `windows-x86_64`/`ctxspan-linux-x86_64` select a subset (the README then lists only those). `scripts/build-binaries-windows.ps1` was parsed and run under PowerShell 7.4 on Linux with stubbed `cargo`/`rustup` (host guard, argument rejection, `dist\` copy, README), not on a real Windows host
- Working tree only; no commit, no version bump

### Visualize «Диагностика» open by default — 2026-12-06 (working tree)

Owner request: the diagnostic collapser is more convenient open. Client-side only, contracts unchanged.

- [x] **Default open** — `<details id="diag-tabs" class="diag-tabs" open>`; `selectTab()` opens it for a diagnostic tab (`if (diagActive) diag.open = true;`) and no longer force-closes it on «Обзор»/«Изменения»
- [x] **Manual collapse works** — the `toggle` guard that re-opened a collapsed panel while a diagnostic tab was active is removed, so the summary always collapses (the active panel stays visible, the summary keeps `Диагностика: <name>`); `.diag-tabs:not([open]) .diag-row { display: none; }` makes the collapse actually hide the tab row (the author `display: flex` used to override the browser default); onboarding «Где дыры» and `#tab=holes|modules|…` still open it, the state is not persisted across reload
- Tests: `visualize_p2_page_markers` asserts the `open` attribute, the conditional open, the absence of the old force-close/reopen code and the `:not([open])` CSS rule; `cargo test --workspace` — 103 suites, 877 passed, 0 failed (`visualize` 27/27). Page 306 581 bytes (340 796 with `--files crates/ctxspan-core/src/impact.rs`), CSS 30 149
- Browser check (default, `--files`, workspace servers): open on first load, open across «Обзор»/«Изменения», collapses/reopens, diag tab from collapsed opens, deep links and onboarding reopen; console 0 errors
- Working tree only; no commit, no version bump

### Visualize UI/UX — final browser acceptance — 2026-12-06 (working tree)

The tester re-ran every round in the in-app Chromium on a fresh build (default `39355`, `--files crates/ctxspan-core/src/impact.rs` `41173`, `--workspace /tmp/opencode/ws-p2.yaml` `40441`) and found **no remaining defects** across rounds 1–4b (26 fixed: 6 + 11 + 6 + 2 + 1).

- [x] **Round 4b verified** — module 19/78 → click `ImpactSeverity` → 19/78 + node card; overview 50/120 → click `mod:ctxspan` → 50/120; cycle 20/36 → click `C` → 20/36; switching to «Изменения»/«Путь»/«Граница»/«Дыры» still clears; module → node → Back → Forward keeps 19/78
- [x] **Round 4 re-verified** — reload and `#sel=mod:…&tab=modules` → 19/78 with `#live` «узлов: 19»; `MultiGraph.len` 50/82 → `MultiGraph.impact` 9/13 → Back → 50/82, Forward → 9/13
- [x] **Round 3 and earlier re-verified** — Back/Forward chain; repo chip keeps the tab on holes/modules/hubs/route/boundary/impact; blast 0 targets says «Blast идёт от узла: целей не найдено.»; hole chip `aria-pressed`/`is-active`; impact «важность средне, низко» + legend «Цвет кольца — важность…»; all-repos boundary has 20 `mod:` per repo; all 17 route/gql list items and the user repro (`GET /api/deep` 4/3, no start card); workspace topic cross-repo 7 nodes/1 `CROSS`; search, callers, cycles, hubs, holes, modules, impact (18/36, filters, sort, progress, seeds, reset), exports, theme, onboarding/demo, deep links, zoom/legend/speed/hotkeys
- Console 0 errors on all three servers; network only the expected `net::ERR_ABORTED` on rapid navigation. Page 306 907 bytes (341 122 with a change set), CSS 30 094. `cargo test --workspace --no-fail-fast` — 103 suites, 877 passed, 0 failed; `visualize` 27/27
- Working tree only; no commit, no version bump

### Visualize UI/UX round 4b — 2026-12-05 (working tree)

The regression pass after R4-1/R4-2 found one medium defect of the BUG-1/BUG-7 class; fixed client-side, contracts unchanged. Findings: [VISUALIZE.md § UI/UX round 4b](VISUALIZE.md#uiux-round-4b-fix-2026-12-05).

- [x] **R4-3 click inside a module/cycle graph** — `TAB_OWNS.node` now also owns `"module-focus"`, `"modules"` and `"cycle"`, so `focusNode → fillCard → selectTab("node")` keeps the drawn canvas and shows the node card; `TAB_OWNS.modules`/`TAB_OWNS.cycles` keep their modes, so switching to «Изменения»/«Путь»/«Граница»/«Дыры» still clears
- Tests: the `TAB_OWNS.node` markers were updated and the node-tab ownership of the module/cycle modes is asserted; `cargo test --workspace` — 103 suites, 877 passed, 0 failed. Page 306 907 bytes (341 122 with a change set), CSS 30 094, TTFT 126 / 164 ms

### Visualize UI/UX round 4 — 2026-12-05 (working tree)

The fourth browser pass re-checked round 3 and found two remaining defects; both fixed client-side, contracts unchanged. Findings: [VISUALIZE.md § UI/UX round 4](VISUALIZE.md#uiux-round-4-fixes-2026-12-05).

- [x] **R4-1 module deep link** — `applyHashState` is `async` and, for `hash.tab === "modules"`, selects the tab without history, `await openModule(hash.sel)` and skips the trailing `selectTab` (`hashTabDone`); boot awaits the restore, so a reload/deep link rebuilds the module picture and `#live` matches the canvas
- [x] **R4-2 Back to a neighbour** — `canvasAnchor` records the id the picture was drawn for; for `tab === "node"` the fast `focusNode` path needs `canvasAnchor === state.sel`, so Back into A redraws A's neighbourhood when A was only a neighbour on B's canvas; module/path/cycle/overlay pictures keep the fast path
- Tests: `visualize_p2_page_markers` extended (`hashTabDone`, awaited `openModule`, module nodes remembered for the card, `canvasAnchor` writes/clear, anchor-aware condition); `cargo test --workspace` — 103 suites, 877 passed, 0 failed. Page 306 646 bytes (340 861 with a change set), CSS 30 094, TTFT 116 / 152 ms

### Visualize UI/UX round 3 — 2026-12-05 (working tree)

The third browser pass re-checked round 2 and found six remaining defects; all fixed client-side, contracts unchanged. Findings: [VISUALIZE.md § UI/UX round 3](VISUALIZE.md#uiux-round-3-fixes-2026-12-05).

- [x] **R3-1 Back/Forward** — `historyRestoring` + `historyRestoreToken` suppress `pushHistory`/`updateHash` for the whole awaited `popstate` restore; Forward stays enabled
- [x] **R3-2 repo chip** — `refreshRepoScoped` keeps the active tab (`keepTab` into `loadNeighbors`/`runImpactFiles`/`loadBlast`) and re-scopes the selection with `rootOverride = repoFilter`; `loadNeighbors` prefers the chip over a remembered `nodeRoot`
- [x] **R3-3 blast hint** — `tabHint("impact")` returns the blast sentence in blast mode; refreshed by `setAffectedMode`
- [x] **R3-4 hole chips** — `syncHoleChips()` + `data-kind` keep `aria-pressed`/`is-active` in step with `#holes-kind` after a click
- [x] **R3-5 impact Russian** — `#impact-count` reads `важность средне, низко`; legend/help/sort/overlay/handoff use `важность`, raw token only in `title`/export
- [x] **R3-6 all-repos discovery** — `loadDiscoveryKinds` queries every `workspace.repos[].root` and merges by `(root, id)`, so boundary `mod:`/`crate:`/`pkg:` lists both repos
- Tests: `visualize_p2_page_markers` extended; `cargo test --workspace` — 103 suites, 877 passed, 0 failed. Page 304 802 bytes (339 017 with a change set), CSS 30 094, TTFT 124 / 133 ms

### Visualize UI/UX round 2 — 2026-12-05 (working tree)

The second browser pass found 11 defects; all fixed client-side (`visualize.html`/`visualize.css`), contracts unchanged. Findings: [VISUALIZE.md § UI/UX round 2](VISUALIZE.md#uiux-round-2-fixes-2026-12-05).

- [x] **BUG-7 boundary canvas** — `TAB_OWNS.node` also owns `boundary`, so `drawBoundary → fillCard → selectTab("node")` no longer wipes the boundary picture
- [x] **BUG-8 Back/Forward** — `applyNavState` rebuilds `openModule`/`drawCycle`/`runRoute`/`runBoundary`/`loadNeighbors` from `state.sel`+`state.tab`; the history state carries `root`; the start card is suppressed whenever a node is selected
- [x] **BUG-9 workspace all-repos** — `runRoute(root)`/`runBoundary(root)` render `ambiguous` candidates through `showMatches(..., onPick)`; discovery dedupes `(root,id)` and shows `репо:`; path is repo-scoped with a «выберите репозиторий» hint; saved view + hash carry `root`; start card hidden behind visible matches
- [x] **BUG-10 impact root** — overlay records keep `root`, `selectImpactTarget` remembers the node, `loadNeighbors` falls back to `nodeRoot(id)`; card/detail show `репо:`
- [x] **BUG-11 modules/hubs** — all-repos empty state says «Выберите репозиторий…»; `refreshRepoScoped()` resets `modulesLoaded`/`routeSuggestLoaded`/`boundarySuggestLoaded`
- [x] **BUG-12 impact localization** — `matchedByRu` for `exact/suffix/contains/directory/ambiguous/none/test_excluded`; ambiguous inputs leave `unmatched_files` for «уточните путь или репозиторий»; severity chips/filters/legend/badges use `sevLabel`
- [x] **BUG-13 field suggestions** — token/timer-invalidating `close()`, Esc stops propagation only while open, `click` selection (Enter/Space), blur guard for focus inside the list
- [x] **BUG-14 age** — `ageLongRu` carries 60 minutes into the hour
- [x] **BUG-15 Esc** — `#shortcuts` closes first, then the suggestion list, then `#export-menu`, only then the selection
- [x] **BUG-16 copy/state** — blast 0 targets gets a blast hint, the callers note no longer repeats `omitted_by_limit`, hole chips expose `aria-pressed`/`is-active`
- [x] **BUG-17 cycles** — `drawCycle` sets the root, fills the card with `keepTab`, refreshes crumbs and announces «Цикл N из M»
- Tests: `visualize_p2_page_markers` extended; `cargo test --workspace` — 103 suites, 877 passed, 0 failed. Page 302 144 bytes (336 359 with a change set), CSS 30 094, TTFT 137 / 159 ms

### Visualize UI/UX round 1 — 2026-12-05 (working tree)

The first full browser UI/UX pass on `visualize` found six defects; all fixed client-side (`visualize.html`/`visualize.css`), contracts unchanged. Findings: [VISUALIZE.md § UI/UX round 1](VISUALIZE.md#uiux-round-1-fixes-2026-12-05).

- [x] **BUG-1 route canvas** — `TAB_OWNS.node` owns `row`/`path`, so a route/path drawn by `runRoute` is not cleared by `fillCard → selectTab("node")`; start card stays hidden
- [x] **BUG-2 workspace duplicate ids** — match/suggestion/hole/hub clicks pass the candidate `root`; `dedupeMatches` keys by `(root, id)`; the card shows `репо: <name>`; explain/callers/blast/load-more resolve the root from `catalog`
- [x] **BUG-3 stale suggestions** — `closeSuggest()` invalidates the token and debounce timer; blur closes through it, so a late `/api/find` cannot re-open the list
- [x] **BUG-4 Esc** — the input stops Esc propagation only while the suggestion list is open; the second Esc still clears the selection
- [x] **BUG-5 Russian stale/status/source** — Russian stale summary with the raw English reason in «Подробности»; `missing/stale/invalid` → `не найден/устарел/некорректен` (raw in `title`); impact source `файлы` (raw token in `title`)
- [x] **BUG-6 header counters** — `paintHeaderStats()` follows the active repo chip; no chip shows the aggregate labelled `весь workspace`
- Tests: page markers + workspace `neighbors` root check; `crates/ctxspan/tests/visualize.rs` 27; `cargo test --workspace` — 103 suites, 877 passed, 0 failed. Page 291 412 bytes (325 627 with a change set), CSS 30 021, TTFT 160 / 162 ms

### Visualize P2 — 2026-12-05 — V-21…V-30 (working tree)

The P2 iteration of the [visualize product review](VISUALIZE_REVIEW_2026-12-05.md): the page is usable at scale, from the keyboard, in a dark theme, with honest repository identity, persisted state, one affected surface, an agent hand-off and a workspace view. P0 (`R1…R9`) and P1 (`V-09…V-20`) are unchanged; every existing endpoint and JSON field stays; all changes are additive. Contract: [VISUALIZE.md § P2](VISUALIZE.md#product-ux--p2-iteration-2026-12-05).

- [x] **V-21 continuation** — `Показать ещё 50` for the neighbourhood, affected targets and callers; the request raises the server `limit` (50→500) and keeps selection/filters/zoom; `#walk-limit` names the active cap; `omitted_by_limit` is the action, not a footer sentence
- [x] **V-22 keyboard/ARIA** — skip link, `:focus-visible` rings, arrows/Home/End in both tablists, `/` search, `f` fit, `?` help, `#live` announcements, `aria-current` breadcrumb, icon labels
- [x] **V-23 zoom/theme** — semantic zoom (edge labels below 0.55, node names only below 0.2, rendered text ≥ 10 px, halo), `Светлая/Тёмная/Как в системе` with CSS variables and Cytoscape repaint, persisted theme, 6/6 contrast pairs ≥ 4.5:1 in both themes
- [x] **V-24 identity** — header path + `branch · short HEAD` (git, `.git/HEAD`/`packed-refs` fallback), index age/stamp, stale reason, `не git-репозиторий`; `/api/meta` additive `git/branch/head/stale/stale_reason/index_age_seconds`
- [x] **V-25 persistence** — per repo `ctxspan.view.v1:<root>`: tab, node, filters, edge kinds, depth, hidden/marked, zoom/pan, theme, onboarding; hash wins; `#reset-view` keeps review progress
- [x] **V-26 one affected surface** — `Изменения`/`Кого заденет` switch over the same table; blast gets severity/direction/confidence/chain/checkboxes/grouping/export; files form stays first-class; blast without a node shows only its empty state (no impact table, counters or change source); one Russian sentence explains the difference
- [x] **V-27 handoff** — ready Russian prompt per task (explain/impact/route) with id + `path:line`, copy button, collapsed MCP/CLI instructions; client-only, no new endpoint
- [x] **V-28 workspace** — `visualize --workspace <yaml>` via `MultiGraph::open_workspace`; `/api/meta.workspace` with repos/counts/ages/links; repo chips + additive `root` filter; cross-repo targets labelled; dashed cross links when drawable, otherwise an honest note
- [x] **V-29 progress/cancel/measurement** — one `AbortController` per request key: a repeated impact/search replaces only its own key, boot `cycles`/`hubs`/`coverage`/`meta` run in parallel; task bar after 250 ms with Russian labels, `Отменить` aborts all, cancelled requests keep the previous picture, `Раскладываю N узлов…`, `#speed` with TTFT (also on the initial `--files` impact)/request/render ms; measured 127/140 ms here, 444 ms on a 22 950-node synthetic graph
- [x] **V-30 onboarding/legend** — per-repo dismissible card with three real questions + `Демо` on the impact fixture (honest note when absent); `Обозначения` explains colours, severity, direction, confidence and the static-analysis caveat
- Additive HTTP: `limit` on `neighbors`/`blast`/`coverage`; `root` on 18 list/search endpoints; `/api/meta` identity/workspace; `visualize --workspace`
- Tests: `crates/ctxspan/tests/visualize.rs` 22 → 27; `cargo test --workspace` — 103 suites, 877 passed, 0 failed. Page 285 993 bytes (320 208 with a change set; before UI/UX round 1), CSS 29 917, no external refs

### Visualize P1 — 2026-12-05 — V-08…V-20 (working tree)

The P1 iteration of the [visualize product review](VISUALIZE_REVIEW_2026-12-05.md): the review workflow is complete for a developer and a reviewer. P0 (`R1…R9`) is unchanged; every existing endpoint and JSON field stays; all changes are additive. Contract: [VISUALIZE.md § P1](VISUALIZE.md#product-ux--p1-iteration-2026-12-05).

- [x] **V-09 ranked targets** — grouped by file with a collapsible head and count; compact two-line rows at any width (name + severity badge, then kind/path/distance/direction/edge/confidence), sidebar `clamp(360px, 32vw, 560px)`; sort severity/distance/file/name, kind and file-text filters, reset; counter `N из M целей`; a selected target hidden by a filter clears the chain and says so
- [x] **V-10 review progress** — per-target checkbox, `проверено N из M целей`, hide reviewed, reset; `localStorage` key `ctxspan.review.v1:<root>|<sorted files>`; canvas hides reviewed rows
- [x] **V-11 change context** — `источник изменения: files / since:<ref> / staged / working_tree`, matched files (`N узлов в файле`, `matched_by`), `не найдено в графе`, summary `файлов · изменённых узлов · целей`
- [x] **V-12 autocomplete** — 260 ms `/api/find` dropdown, grouped by kind, exact-first `= name`, deduped, `N совпадений`, ↑/↓/Enter/Esc/click, recent queries (max 5 + clear) in `localStorage`
- [x] **V-13 discovery** — boundary list (`pkg:`/`crate:`/`mod:`) and route/gql list; a click fills and submits; opening `Путь` fills empty `#graph-path-from`/`#path-from` from the selected node (id + `moduleIdOf`), `Модули → Откуда` prefilled the same way; typed values are kept; per-field typed suggestions
- [x] **V-14 hubs** — full wrapping names (`title` = id), `#hubs-query`, grouping by module, `вызывают:`/`вызывает:` degree, click opens the neighbourhood
- [x] **V-15 cycles** — self-recursion hidden by default, min length 2–6, totals `циклов · связей · скрыто`, shared edges `рвёт N циклов` computed from visible cycles, `показать ещё` pages of 20, selection kept
- [x] **V-16 holes** — kind count chips, kind filter, tests/fixtures hidden by default (server policy + a client regex with whitespace boundaries for relative `fixtures/...`), counters/`показано N из M` follow the visible rows, Russian empty state when all are hidden, grouped by kind, Russian explanation, click opens the node
- [x] **V-17 node card** — copy id/path, confidence + `file:line` per relation, `Почему?` via `/api/explain`, `Слепые зоны` (verbatim extractor limitations inside a collapsed details), editor fallback with copy path
- [x] **V-18 textual chain** — `A —CALLS→ B` steps with `file:line` + confidence and Russian status; callers depth 1–3, one textual chain per caller, cap 50 + `показать ещё`
- [x] **V-19 export/share** — copy link, PNG (`cy.png`), SVG serialized by hand (no new dependency), Markdown report, right-aligned menu (`right: 0`, `max-width: calc(100vw - 16px)`) that closes on outside click/tab switch/item/Esc, print CSS with `#print-report`
- [x] **V-20 history** — breadcrumbs, `pushState`/`popstate`, hash `sort`/`fkind`/`ffile`/`hide`, Esc returns to the previous selection
- [x] **V-08 language** — Russian UI; server English moved to collapsed details/tooltips or mapped (`WHY_RU`, `UNLINKED_RU`, Russian cycle/hub/hole sentences)
- Additive HTTP: `/api/explain`, `/api/callers-tree` (depth 3), `/api/kinds`; `cycles?limit`, `coverage?include_tests`; init `source`
- Tests: `crates/ctxspan/tests/visualize.rs` 17 → 22; `cargo test --workspace` — 103 suites, 0 failed. Page 232 493 bytes / 266 917 with a change set, CSS 24 324, no external refs

### Product review follow-up — 2026-12-05 — P-18…P-36 (v0.10.1, working tree)

Checking v0.10.0 as a product for an AI agent on `dmp-frontend` / `dmp-backend` ([PRODUCT_REVIEW_2026-12-05.md](PRODUCT_REVIEW_2026-12-05.md), verdict "needs work") → the entire priority list P-18…P-36 was implemented and re-checked on the same repositories. Release binary, before/after measurements — in §7 of the report.

- [x] **P-18 mod-seeds** — `impact` takes `mod:` as a seed when a file has no symbols, and adds `mod:` next to symbols; IMPORTS-only paths = low. `src/App/const.ts` 0→50, `src/route.ts` 0→20
- [x] **P-19 middleware / CJS exports** — synthetic `fn:…#default`, `app.use(fn)`, `app.use(() => fn())`, `app.use(async (…)=>{fn()})`, bare `X.use(router)`, `new express.Router()`, inline `require('./x')`; `impact src/userMiddleware.js` 0→32 (31 route)
- [x] **P-20 Apollo Codegen** — `ApolloReactHooks.useMutation(Document)` → `gql:` node; gql without incoming CALLS 99/107 → 1/107
- [x] **P-21 route config** — `RouteNames` map, `{path, component}`, lazy wrappers `import()`, barrel `export { default } from`; `route:UI` + RENDERS, 16/16 active (the 17th is commented out)
- [x] **P-22 Next.js gate** — the extractor only when `next` is in `package.json`/`next.config.*`; in CRA, false routes 0
- [x] **P-23 client graph** — `GraphStore::is_client_graph()`, `coverage.client_operations`; frontend holes 106→0
- [x] **P-24 GraphQL/Mongoose mixins** — `serviceType`/`methodName`, `new XService()`, inherited CRUD (`this.get*/create/…`), alias chains, Mongoose fields (`mongo_field:*` + CONTAINS, field-level READS/WRITES from selectors and `$set`); `route_to_data` for `gql:`/`route:` no longer spends depth on RESOLVES/HANDLES. Backend gql ok 20/140 → **84/140**
- [x] **P-25 workspace GraphQL** — `LinkKind::Gql` (server/client role by RESOLVES), `link.gql`, cross-repo traversal; FE↔BE 1→**31** links (30 gql)
- [x] **P-27 callers guidance** — `hook:`/`component:` without CALLS → `no_edges` + counters `USES_HOOK`/`RENDERS`
- [x] **P-28 test policy** — `coverage` excludes tests (`test_holes_excluded`, CLI `--include-tests`, MCP `include_tests`); `blast_radius` hides test nodes (`test_nodes_hidden`)
- [x] **P-29 gql_type + operation names** — `type` only top-level; the gql node name = the operation name (`find AccountList`), the id stays `Type.field`
- [x] **P-30 span** — an ambiguous anchor walks specific candidates: "DatasetRequest request status change" → 36 nodes / 48 edges
- [x] **P-32 shared/find --workspace** — both accept a workspace yaml; `--config graph.db` gives a readable error
- [x] **P-33 references no_edges**, **P-34 README perf (2.0–2.1×, 21.3 s)**, **P-35 doctor build-artifact → info**, **P-36 impact `summary.blind_spots`** (module-only seed, router config, middleware order)
- [x] **P-31** — verified: the CLI already returns `status`/`next_step`
- [x] **Minor items (second pass)** — `unlinked_kind: external` (the chain ended at a client of an external service/ClickHouse/blockchain/outbox) and `test_fixture` (a route from `*.spec.*`); barrel re-exports `export {x} from` and `export * from` no longer break CALLS; `this.<field> = createX(...)` → `this.<field>.method()` leads to the module/class of the factory (0.80); `gql_op:<OperationName>` + `ALIASES` for operations with a shared root field
- Tests: `cargo test --workspace` green; golden `v0.10-impact.json` updated deliberately (mod-seed). Release indexing: backend 12.3–14.4 s, frontend 17.3–19.6 s

### v0.10 — 2026-12-05 — impact vertical slice: P-01…P-11, P-13, P-14, P-16

**Every item went through the architect → implementer → review → fix → PASS cycle.** Reports: `/tmp/opencode/reports/`, reviews: `/tmp/opencode/reviews/`, plans: `/tmp/opencode/plans/` (session artifacts, not committed to the repository). Result: `cargo test --workspace` — **850 passed / 103 suites**, exit 0; version **0.10.0**; ctxspan graph — **4520 nodes / 9660 edges** (jobs 8).

- [x] **P-01 `ctxspan impact`** — diff/files → affected nodes. `--files/--since/--staged/--working-tree/--stdin`, text/json/markdown, `schema: ctxspan.impact.v1`. Two passes: incoming dependents + outgoing effects; data/env/topic are terminal. Paths: exact + suffix + `matched_by`; seeds are leaves, global sort. 3 reviews, PASS (`P-01-review-3.md`); fixed nearest-path merge, seed order, multi-graph counters/`next_step`
- [x] **P-02 MCP `impact` + `context`** — tool #13/#14; `impact(paths, depth, limit, include_tests, root?)` without git, `context(text, budget, root?)` → `status: ok|partial|not_found` + anchors + `next_step`. 14 tools, JSON-RPC E2E 10, PASS (`P-02-review.md`)
- [x] **P-03 `setup` multi-host + `doctor`** — Cursor, Claude Code (project `.mcp.json`; we do not write `~/.claude.json`), VS Code, Copilot, Windsurf/Devin, OpenCode; `--host/--project/--dry-run/--force/--print`; JSONC keeps comments; atomic write keeps mode 0600; re-run merges `cwd`/`env`. `doctor`: `ctxspan.doctor/1`, exit 0/2/1, holes = info. 2 reviews, PASS (`P-03-review-2.md`)
- [x] **P-04 demo + quickstart** — `scripts/demo.sh` (temp dir, no network, no `.ctxspan` in the repo, `--strict`), `docs/QUICKSTART.md`, a short README top, 2 E2E. PASS (`P-04-review.md`)
- [x] **P-06 impact quality** — `ImpactSeverity` (critical only for API/data/infra nearby), severity-first ranking, `checklist` top-N, confidence/severity summary, `--fail-on` (**exit 3**, clean stdout, reason on stderr), refined test filter. Candidate traversal no longer depends on `--limit`: `--limit 1` does not drop critical/high. 2 reviews, PASS (`P-06-review-2.md`)
- [x] **P-07 `explain` + evidence/unknowns** — CLI + MCP tool #15; `why` for all 17 edge kinds, `defined_by` (incoming DEFINES only), `incoming`/`outgoing`, extractor limitations verbatim from `docs/EXTRACTORS.md`, `unlinked`/`partial`, no snippets. 2 reviews, PASS (`P-07-review-2.md`)
- [x] **P-10 field/column-level impact** — Prisma: map `field → column` (`@map`/`@@map`), select/include/where/orderBy/data/create/update/upsert/delete, AND/OR/NOT, nested relations; TypeORM: `property → column`, arrays `insert([...])`. Table edges preserved, dynamic keys/spread/variables are skipped. Fixture `v0.10-field` (6 negative cases), golden; v0.4/v0.5 goldens not broken. 2 reviews, PASS (`P-10-review-2.md`); Sequelize — a separate follow-up
- [x] **P-05 GitHub Action** — composite `action.yml` + `scripts/action/*`: base/merge-base resolution, SHA256SUMS install, `git diff -z` → `impact --stdin`, markdown comment + JSON artifact + `--fail-on` gate (exit 3), idempotent comment by marker + own login, fork 403 → summary, 60k truncation; 77 unit + 39 e2e dry-run. PASS (`P-05-review.md`). External check — a real PR (live `gh`, macOS/Windows) — was not performed
- [x] **P-08 visualize: overlay + path + callers** — `visualize --files/…/--impact`, `--from/--to/--kinds/--direction/--path-hops`, `--callers`; deterministic BFS (`MemoryGraph::shortest_path`), `/api/impact`/`/api/path`, severity/direction rings, path row, hash state; 16 E2E. A real Chromium gate passed: impact/filters/path `out|in|both`/combined/reload, 0 console errors; a layout regression found (leftovers stretched the canvas up to 5%) was fixed. PASS (`P-08-review.md`)
- [x] **P-09 workspace / cross-repo** — `ctxspan.workspace.yaml` + `.ctxspan/workspace.json` (`ctxspan.workspace.v1`), matching topic 0.90 / env 0.60 / http 0.70 / data 0.60 / package 0.85, `http_call` for unresolved client calls, cross-BFS with roles/cycles/caps, stale + auto-refresh, CLI `workspace init|link|list|validate|remove`, `impact --workspace/--repo/--no-cross-repo`, `serve --workspace`, MCP params; 15 workspace E2E. 3 reviews, PASS (`P-09-review-3.md`); fixed package-links, canonical suppress, exit 0/2/1, future-timestamp wrap
- [x] **P-13 parallel index + progress + timings** — deterministic `map_files_ordered`, 3-phase TS/Rust, single-writer `write_batch` + `busy_timeout`, `--jobs/--timings/--json/--quiet/--progress`, `stats.last_index`; jobs 1/2/4/8 byte-identical, incremental parity, golden unchanged. ~1.3× on 277 files and 2.1× on synthetic (the 4–5× goal was not reached, dmp was not measured — recorded honestly). Also fixed a pre-existing incremental IMPORT drift (`all_files`). PASS (`P-13-review-2.md`)
- [x] **P-14 distribution** — `scripts/install.sh`/`install.ps1` (21 offline tests, fail-closed SHA256SUMS, atomic replace, `--uninstall` without network), Homebrew formula, Scoop manifest, Docker 15.7 MB non-root (`--user`, `/repo/.ctxspan`), release guard "tag == Cargo version", 5 assets + SHA256SUMS, `upgrade --check` + checksum; version 0.10.0. PASS (`P-14-review-2.md`). Publishing (tag/release/tap/bucket/ghcr) — an external step
- [x] **P-16 extractor registry** — 21 static entries, frozen order (both permutations produce an identical graph), `extractors.enable/disable/options`, `--extractors/--no-extractor`, `extractors list`, doctor check, `catch_unwind` + `partial/failures`, Prisma `field_level`; goldens v0.1–v0.11 unchanged. PASS (`P-16-review-2.md`)
- [x] **P-11 `this._model` — spike** — fixture `v0.10-model`: holes 2→0, routes 0/7→7/7, +20 synthetic fn/INHERITS, 12 new pairs / 0 wrong, negatives without edges. Result: **NO-GO / NOT MEASURED** against the §2.9 gate — there is no local real repository with the pattern (dmp-backend), G2/G4 not measured. Patch and evidence: `/tmp/opencode/p11-spike/`
- [x] **Other** — SIGPIPE: `ctxspan … | head` no longer panics (default SIGPIPE); `workspace list` returns `status`; documentation: README/QUICKSTART/INSTALL/CONFIG/CI/PROJECT_OVERVIEW/GOLDEN_GRAPH/NODE_IDS/EXTRACTORS/GAPS/KNOWLEDGE_BASE (ADR-032/033)
- [ ] **On demand (not started):** P-12 Go extractor, P-15 OpenAPI client ↔ server, P-17 opt-in usage log. In the backlog they are marked "on confirmed demand" / parking; P-09 `http_call` already covers part of the HTTP boundary

### Product review — 2026-12-05 — v0.10.0 on dmp-frontend / dmp-backend

Checking the product as a "tool for an AI agent" on real repositories (`dmp-backend` 1684 files, `dmp-frontend` 3647 files). Full report and priority list: **[PRODUCT_REVIEW_2026-12-05.md](PRODUCT_REVIEW_2026-12-05.md)**.

- Verdict: **needs work**. Navigation (`find`/`callers`/`callees`/`explain`) and the import graph work; impact and end-to-end data flow do not.
- **Update:** the entire list P-18…P-36 is implemented and re-checked on the same repos — see §7 of the report (plateau: no critical/large findings).
- Backend: `route_to_data` gql **20/140 ok**; 107 operations in mixin files, 94 `no_data`; 21 collection holes; 47 routes, 5 of them test, 10 with data.
- Frontend: 99/107 gql nodes are isolated (Apollo Codegen hooks not linked to documents); 17 routes in `src/route.ts` not extracted; 3 false Next.js routes; `coverage` — 106 false gql holes.
- Impact: `src/userMiddleware.js` → 0 affected, `src/userRolesMiddleware.ts` → 1 low, `src/App/const.ts` (50 importers) → 0, `src/route.ts` → 0.
- Workspace FE↔BE: 1 link (`env:SENTRY_DNS`), `cross_repo_targets = 0`.
- P-11 on the real repo: collections 21→12, but no gain for route/gql (20/140, 10/47) — **GO only as part of P-24**.
- P-13 on dmp: **2.0–2.1×** (jobs 1→8), not 4–5×; backend 14.6–17.3 s, frontend 21.3 s.
- New backlog: **P-18…P-36** (P0: mod-seeds, middleware/anonymous exports, Apollo codegen, route config, nextjs gate, client gql coverage, mixins, workspace gql).

### v0.9.6 — 2026-12-04 — `boundaries` pagination

- [x] `boundaries` (CLI and MCP) accepts `offset`: pages of 50 from the sorted id set, `offset` is repeatable — pages are stable between calls
- [x] Response: `offset` + the existing `imported_by_total`/`imports_total`; `partial: true` and `next_step` with the next page number, only while there is something to show
- [x] CLI `ctxspan boundaries <name> --offset 50`; MCP param `offset` (optional)
- [x] Live check on dmp-backend: `pkg:mongoose` → 50 (offset 0) / 50 (50) / 26 (150) of 176, at 150 `partial: false`
- [x] Unit test: the second page does not overlap the first, totals are stable, the last page is not `partial`

### v0.9.5 — closed 2026-12-04 — usage report v6 dmp-backend

- [x] `route_to_data`: `status: unlinked` is no longer ambiguous — `unlinked_kind` added (`no_handler` / `no_resolver` / `no_data`). Previously the agent could not tell "no resolver" from "resolver exists but there is no data" except by parsing the note text or looking for `RESOLVES` in `edges` (finding #10 of the v6 report)
- [x] Unit tests for all three reasons (route without `HANDLES`, gql without `RESOLVES`, a route with a handler but no data)
- [x] v6 confirmed v0.9.4: **140/140** gql operations with `RESOLVES`, `coverage` 21, everything else without regressions
- [x] Verified on the 22:12 binary: the v6 findings about `span` and `PATCH /:id` are outdated — `span` finds `SegmentBuildTask`, `route-to-data "PATCH /:id"` resolves to `route:PATCH /:id` on its own
- [ ] Not done (and why): assigning resolvers `fields.get.resolve = ...` — these are fields of a nested wrapper type, not root operations, there is no node in the graph; CALLS in function-property bodies of an object (`commonResolve: (…) => {}`) — in one dmp there are 590 such properties, nodes and name collisions are not justified; dynamic `serviceType[methodName]()`; `this._model`; columns; test noise

### v0.9.4 — closed 2026-12-04 — usage report v5 dmp-backend

- [x] `boundaries`: `imported_by`/`imports` gained `imported_by_total`/`imports_total` — how many edges there are in total before the `limit` cut. `pkg:mongoose` honestly shows **50 of 176** + `partial: true`, not just "truncated"
- [x] GraphQL scope-wrapper from `queryMixin`/`mutationsMixin`: `activityLog: queries.activityLog` → `RESOLVES` to the mixin's `commonResolve` (a local `const X = queryMixin({...})` is expanded, `commonResolve` gets a synthetic `fn:file#commonResolve`); gql holes **1 → 0**
- [x] Unit tests: totals under `limit` (`boundaries`), mixin `commonResolve` as a field resolver
- [x] v5 confirmed v0.9.3; the report's findings about `span` and `PATCH /:id` are outdated — both work on the 21:55 binary
- [x] dmp-backend v5: **1684 files, 7788 nodes / 21406 edges**; `coverage` **21** (21 collections, gql 0, route 0)
- [ ] Not done: `this._model` in the base `CrudService` (21 collections); factories with dynamic `serviceType[methodName]()` (`OrderService.getBrands`); field/column impact; test noise in `blast_radius`/`find`

- [x] CALLS from the body of an inline route handler: synthetic `fn:file#METHOD /path` is also created in the TS extractor (`routes.rs`), so `callees` is no longer empty; `POST /pipeline/job/upload-output/:id` → `status: ok`, `CALLS JobService.setOutput` → `WRITES collection:Job` (TC-13 fully closed)
- [x] `route_to_data` by short name prefers the `route`/`gql` node when the name matches a synthetic inline handler: `PATCH /:id` is no longer `ambiguous`, the full `route:` id is not required
- [x] GraphQL resolver factories: `resolve: buildOrgRolesResolver({...})` / `getChildrenByFilteredParentQuery({...})` → `RESOLVES` to the factory function (its closures already carry CALLS); for this, the shorthand export expands a local `const X = {...}`; gql holes **9 → 1** (`Query.activityLog` from `queryMixin` remains)
- [x] `span`: anchors by plain symbol names without backticks (`CrudService`, `save_user`); `find` filters out non-existent ones, prose words are not picked up
- [x] Unit tests: CALLS from an inline handler, route-preference in `route_to_data` (single + multi graph), graphql-js resolver factory, span by a plain symbol
- [x] dmp-backend v4: **1684 files, 7787 nodes / 21405 edges**; `CALLS 4192`, `RESOLVES 151`, routes 47 / HANDLES 50, gql holes **1**, collection holes **21**, route holes **0**
- [ ] Not done: `this._model` in the base `CrudService` (21 collections); field/column impact; mixin-generated gql fields (`activityLog`); env-impact noise at depth 3; broad exclusion of tests from the index

### v0.9.2 — closed 2026-12-04 — usage report v3 dmp-backend

- [x] Fastify no longer parses Express files: `import {Router} from 'express'` / `require('express')` → skip. The extra `HANDLES` from `fastify` on `route:POST /` is gone (TC "extra `POST /`"); `POST /webhooks/vm` remains the only owner of the webhooks handler
- [x] Express inline handler: the final `async (req, res) => {}` gets a synthetic `fn` (`fn:file#METHOD /path`, path/line of the source) instead of an erroneous `HANDLES` on the first middleware; `route_without_handles` stays 0 (TC-13: `POST /pipeline/job/upload-output/:id`)
- [x] TS CALLS through inheritance: `class Child extends Base` + `new Child().create()` / `this.create()` → the method from `Base` along the EXTENDS chain (new: `service.create()` → `CrudService.create`, TC-11)
- [x] Unit tests: Fastify skips Express files; inline handler ≠ middleware; inherited CALLS on a local instance and `this`
- [x] dmp-backend v3: **1684 files, 7787 nodes / 21375 edges**; `CALLS 4182`, routes 47 (was 38) / HANDLES 50, `route:POST /` without a webhooks duplicate, gql holes **9**, collection holes **21**, route holes **0**
- [ ] Not done: `this._model` in the base `CrudService`; field/column impact; GraphQL resolvers returned by a factory (`buildOrgRolesResolver(...)`, `getChildrenByFilteredParentQuery(...)`); mixin-generated fields; `span` by names

### v0.9.1 — closed 2026-12-04 — usage report v2 dmp-backend

- [x] Express mount: `const {router: x} = require('./mod')`, `import {router as x}` and `import * as ns` → prefixes for TS routers with `export const router`; on dmp `/pipeline/...`, `/glossary-terms/...`, `/frontend-dumps` appeared
- [x] `route_to_data`: spec `HANDLES` are hidden when the route has a production handler (TC-12: `GET /glossary-terms/download` → `download`, not `permissionsCoverage.spec.js#handler`)
- [x] TS CALLS: the unique-method fallback no longer picks test targets (`FakeModel.find` removed); resolvers inside `fields: () => ({...})` and local `const X = { resolve() {} }` get nodes and CALLS; the `fields` thunk is no longer counted as a resolver
- [x] graphql-js: shorthand `module.exports = { accessRequestCreate }` + a local const object → `RESOLVES` to `fn:…#accessRequestCreate.resolve`; gql holes on dmp 28 → 9
- [x] Mongo: `createModelWithPlugins`, `Model.discriminator(...)`, model re-export (`export const X = XModel`) → `collection:operations`; `exportOperationsStatistic` gives READS, `operations` is no longer `unlinked`
- [x] `find`: additive `total` and `omitted` — you can see how many matches the limit cut
- [x] Unit tests: nested GraphQL resolver CALLS, test-only CALLS suppression, namespace/destructured router mount, shorthand const resolver, discriminator+alias, find total
- [ ] Not done: synthetic handler for an inline middleware chain; `this._model` in the base `CrudService`; field/column impact; mixin-generated gql fields

### v0.9 — closed 2026-12-04 — usage report dmp-backend

- [x] `find`: exact → case-insensitive contains fallback, additive `matched_by`, CLI `--contains`, MCP `contains`; `shared` is forced exact
- [x] CJS `require('spec')` → IMPORTS (`mod:`/`pkg:`), including destructuring and side-effect; dynamic `import()` is still skipped
- [x] CALLS from `export const handler = () => {}`, `exports.fn`, object-literal `field: { resolve() {} }` / `field: () => {}`; `this.method()`, `new X().method()`, local `const x = new X()`, imported require functions
- [x] graphql-js object schema: `GraphQLObjectType`, `fields` thunk, `...require(...)`, `resolve` method/arrow/identifier, `queryMixin`/`mutationsMixin` `extensions`; spec/tests do not produce gql
- [x] Mongo `this._model`: `super('Literal')`, `super(Model.modelName)`, `this._model = Model`; `create` = WRITE
- [x] node-config env: `config/custom-environment-variables.json` + `config.get('path')` → `env:NAME`; a parent path pulls in nested mappings (≤ 10)
- [x] `route:` path prefers a non-test file on an id collision; a no-op index updates `last_index_at` (schema v4 + `meta`) — a false `stale` after incremental was fixed
- [x] Fixture `fixtures/v0.9-usage/`, golden `fixtures/golden/v0.9-usage.json`, E2E `crates/ctxspan/tests/v09_usage.rs` (5 tests)
- [ ] Not done: field/column-level blast radius; separating `route:` by file; mixin-generated gql fields; broad exclusion of test files

### v0.8 — closed 2026-08-31 — live large stacks

- [x] [V0.8.md](V0.8.md) + pointers AGENTS / DEV / project.mdc
- [x] Clone `/Users/erik/projects/ctxspan-large-oss/` (SHA below). Express swap: Habitica — a custom `{ method, url, handler }` without `app.get`; fallback [NodeBB/NodeBB](https://github.com/NodeBB/NodeBB). Apollo starter: redux + apollo-client v2 + `useSelector`.
- [x] Index + gates + precision ≥ 0.80 (goldens `fixtures/golden/v0.8-large-*.json`)
- [x] Extractors: pg-queries `prepare_typed` + impl; ClickHouse `.rs`; redux `slice:`; Apollo `.graphql` + `graphql()` HOC; Prisma UTF-8 comment
- [x] `scripts/large_stack_acceptance.sh` exit 0 (SKIP: PeerDB CH-Go, Langfuse Nest, Habitica Express DSL)

Clone 2026-08-31 (`--depth 1`):

| Stack | Directory | Origin | SHA | Index |
|------|---------|--------|-----|-------|
| Rust+PG | `peerdb` | PeerDB-io/peerdb | `4d7b5c05c3a91ebf1a45816f6e51461e53f8ba12` | 400 files, 1966 / 4198, 6.3 s |
| Nest+PG | `vendure` | vendurehq/vendure | `6406196ac0e181ca1d18c16402001fe5d0a74344` | 2994 files, 16162 / 46365, 205 s |
| PG+CH | `langfuse` | langfuse/langfuse | `3b0a8a049aac7fdb49de4fdb27fa528e589a54d4` | 5008 files, 24675 / 67482, 407 s |
| Mongo (not Express HANDLES) | `habitica` | HabitRPG/habitica | `368bcef413e00f6c58d07dde8af14ef411282be4` | 1224 files, 4097 / 8163, 39 s |
| Express+Mongo | `nodebb` | NodeBB/NodeBB | `30b70ab4320e9430dbf65c53974c1e4613eed013` | 933 files, 3715 / 3572, 47 s |
| React+Apollo+Redux | `apollo-universal-starter-kit` | sysgears/apollo-universal-starter-kit | `ec9d80d3a8444a40ae9076d175111e5b8130fa12` | 751 files, 2902 / 4648, 7.3 s |

Grep before index: PeerDB — PG migrations + clickhouse in Go (not a TS client / not `clickhouse::`); Vendure — Nest/TypeORM/GQL, CH 0; Langfuse — Prisma+CH SQL+`@clickhouse/client`, Nest 0; Habitica — mongoose, Express DSL; Apollo kit — `redux`/`useSelector`, `apollo-client` v2 / `@apollo/react-hooks`.

Gates: PeerDB R1–R3 (497 CALLS, 17 PG RW); R4 skip. Vendure 8 HANDLES + 75 PG RW + 409 RESOLVES. Langfuse 344 PG RW + 5 ch_table RW. NodeBB 5 HANDLES + 15 collection RW. Apollo 261 component / 64 RENDERS / 6 CALLS→gql / `slice:counter`.

### v0.7 — closed 2026-08-31 — READY FOR PRODUCTION

- [x] Home `~/.ctxspan/ctxspan.yaml`; no `languages`; `graph.db` only in the repo; `serve` without `--config`; walk-up does not take the home yaml for the `$HOME` root (ADR-031)
- [x] Live 9 layers on `/Users/erik/projects/ctxspan-prod-oss/` (SHA in table #3). Swap: Rust `programatik29` 404 → `launchbadge/realworld-axum-sqlx`; Express gothinkster anon handlers → `sahat/hackathon-starter`
- [x] Extractor: Nest `@Controller({ path })`; CJS `exports.fn` + `require` member HANDLES; unique `export const X = gql`; mongoose unique model name + `findById`; **React:** `import` from an npm package is not unique-name RENDERS (ErrorBoundary, precision 1.00)
- [x] Precision ≥ 0.80 on a slice of up to 20 edges: `fixtures/golden/v0.7-prod-*.json`
- [x] `scripts/prod_acceptance.sh` exit 0 (including `serve` from a subfolder without `--config`)

### v0.7 — task #2

- [x] Field `languages` removed; `~/.ctxspan/ctxspan.yaml` — a single yaml (`version`, `ignore`, `index.incremental`); `graph.db` only in the repo
- [x] `init` does not write yaml into the repo; `serve`/`index` without `--config` — walk-up to `.ctxspan/`; E2E `home_config.rs` (two repos + serve from a subfolder)
- [x] ADR-031; CONFIG.md mcp.json without `--config`

### v0.7 — task #3

Clone `/Users/erik/projects/ctxspan-prod-oss/` (outside git graph-ai), `init` without a per-repo yaml. **Rust swap:** `programatik29/realworld-axum-sqlx` → 404; an analog of the same stack [launchbadge/realworld-axum-sqlx](https://github.com/launchbadge/realworld-axum-sqlx).

| Layer | Directory | Origin | SHA |
|------|---------|--------|-----|
| Rust | `realworld-axum-sqlx` | launchbadge/realworld-axum-sqlx | `f1b25654773228297e35c292f357d33b7121a101` |
| Nest + Postgres | `nestjs-boilerplate` | brocoders/nestjs-boilerplate | `9620f159eefe38f47747d02ab162852367c5472c` |
| Express (not counted) | `node-express-realworld-example-app` | gothinkster/… (anon handlers, skip) | `30b68e1e881462b2f4164ea09ab4c4f5699c7b0b` |
| Express + Mongo | `hackathon-starter` | sahat/hackathon-starter | `73faf8c249d050da6d3ec6c7779fd2b6d3d88159` |
| React | `bulletproof-react` | alan2207/bulletproof-react | `9506629ed003a561c6627735480cce4994244bb4` |
| GraphQL | `nestjs-prisma-starter` | notiz-dev/nestjs-prisma-starter | `225e5a906865df237a681c1ad228a3ecf2909326` |
| Apollo | `fullstack-tutorial` | apollographql/fullstack-tutorial | `fca98dec747244a6cd08e3611f826db01617e208` |
| Mongo | *(the same `hackathon-starter`)* | | |
| ClickHouse | `clickhouse-js` | ClickHouse/clickhouse-js | `847809e6425a18f96fa208ed4e29da7615da3f65` |

### v0.7 — task #1

- [x] [V0.7.md](V0.7.md): binary contract, out-of-scope, ban on fixtures/old repos
- [x] Pointers AGENTS / DEV / STATUS / project.mdc

### v0.6 — task #8

- [x] unique `export const NameDocument = gql`…`` across indexed files (like `ApiPath.x` / `KafkaTopics.x`); ambiguous / `${}` / no export — skip
- [x] `useQuery` / `useMutation` / `useSubscription` / `useLazyQuery` / `useSuspenseQuery(UsersDocument)` → CALLS `gql:Query.field` (http-client seed when there is no schema)
- [x] Fixture `fixtures/v0.6-apollo/` (`users.documents.ts` + `UsersPage` + `MissingDocument`); golden `v0.6-apollo.json`; E2E `golden_v06_apollo`
- [x] Checklist [V0.6.md](V0.6.md) #1–#8 closed; embeddings / HTTP MCP / tsc / OQ-22 not started

### v0.6 — task #7

- [x] There is no live mongoose/mongodb next to graph-ai — the OSS repo was not cloned
- [x] mongoose in `mongodb-queries` **was absent** (only native `db.collection('lit')`); EXTRACTORS.md lied
- [x] `mongoose.model` / `model` + `new Schema(..., { collection })` → `collection:`; without the option — the model name as-is, no pluralization
- [x] `User.find()` / `insertOne` on a unique in-file binding; ident / `collection(name)` / `${}` skip
- [x] Fixture `fixtures/v0.6-mongo/` native + mongoose, `users` + `orders`; data-slice / v0.2 goldens untouched
- [x] Golden `v0.6-mongo.json`; E2E `golden_v06_mongo` (check + blast-radius + coverage is not a hole)

### v0.6 — task #6

- [x] Live `/Users/erik/projects/clickhouse-service` (outside git graph-ai): **45** files → **155 / 213**; `ch_table` **0** (`this._connection.query({ query: 'SELECT 1' })` without FROM; interpol `CREATE TABLE ${table}` skip; no `.sql` MergeTree)
- [x] Fixture `v0.5-clickhouse`: `this._connection.query({ query: SELECT … FROM analytics.events })` → READS; `command({ query: CREATE TABLE … MergeTree })` → `ch_table:analytics.extra` + CONTAINS
- [x] ident / `${}` / PG `CREATE TABLE` without ENGINE — skip (E2E `find users` without `ch_table:`)
- [x] EXTRACTORS.md / NODE_IDS; golden `v0.5-clickhouse.json`; E2E `golden_v05_clickhouse` + `index_v05_clickhouse`

### v0.6 — task #5

- [x] `upsert_graph`: `ON CONFLICT(id)` does not overwrite the first non-null `path` (`COALESCE(nodes.path, excluded.path)`); kind/name last-write
- [x] Multiple HANDLES on one `route:` remain (edge PK `src,dst,kind`)
- [x] E2E `crates/ctxspan/tests/route_path.rs` (`nextjs_fastify_route_keeps_first_path`): Next+Fastify in one root; path — `app/api/users/route.ts`
- [x] ADR-030; NODE_IDS: multi HANDLES + first-writer path

### v0.6 — task #4

- [x] Black box: precision CALLS on rust-mini and HANDLES on fullstack-slice ≥ 80% (both **100%**)
- [x] Ground truth from the sources: `fixtures/golden/v0.6-precision-calls.json`, `v0.6-precision-handles.json`
- [x] E2E `crates/ctxspan/tests/precision.rs` (`precision_rust_mini_calls`, `precision_fullstack_handles`)
- [x] mini-redis is not on disk — closed with the rust-mini numbers; Lola clone present, not indexed in this item (`languages: rust` on Nest/React, no graph.db)

### v0.6 — task #3

- [x] `ctxspan coverage` + MCP `coverage`: route without HANDLES, `table`/`ch_table`/`collection` without incoming READS\|WRITES, `gql` without outgoing RESOLVES; full summary, `holes` up to DEFAULT_LIMIT 50
- [x] Fixture `fixtures/v0.6-coverage/` (`table:public.orphans`, `gql:Query.uncovered`); E2E CLI + MCP `serve_coverage_reports_holes`; data-slice `table:public.users` is not a hole

### v0.6 — task #2

- [x] `GraphSession::refresh_if_stale`: reopen sqlite + petgraph if `MAX(file_hashes.indexed_at)` ≠ the value at load; `serve_started_at` is preserved
- [x] MCP `with_graphs(&mut MultiGraph)`; `stats.serve_started_at` / `memory_loaded_at`; ADR-029
- [x] E2E `serve_reloads_petgraph_after_index`; CONFIG: re-index without Restart, a new binary — Restart/Cmd+Q

### v0.1 (closed)

All criteria of [V0.1.md](V0.1.md) are met. Summary:

- Cargo workspace (5 crates), CLI, `.ctxspan/`, tree-sitter Rust, CALLS, SQLite, Query API, petgraph, MCP (6 tools), fixtures/rust-mini, dogfooding mini-redis, README + LICENSE.

Detailed history — in git log and the "STATUS version history" table below.

### v0.2 (closed as a phase)

All numbered tasks of [V0.2.md](V0.2.md) #1–#12 are done. Summary: incremental index, TS/JS, SQL/Mongo/env, Axum HANDLES, blast_radius / env_usage / route_to_data, provenance, golden blast-radius, GeekyAnts dogfooding, README.

The US-1.2 tail (< 5% wall-clock) and OQ-22 incremental serve do **not** block v0.3. Express HANDLES — v0.3 #1. Details — in the blocks below.

### v0.3 documentation

- [x] **[V0.3.md](V0.3.md)** — scope, "done" criteria, order of work (v0.2 style)

### v0.3 (closed as a phase)

All numbered tasks of [V0.3.md](V0.3.md) #1–#8 are done. Summary: Express/NestJS HANDLES, GraphQL RESOLVES, React RENDERS, http-client CALLS, golden fullstack UI→API→data, GeekyAnts dogfood (`route` + HANDLES), README v0.3.

OSS NestJS/React and URL-matching precision do **not** block closing the phase.

### v0.3.2 documentation

- [x] **[V0.3.2.md](V0.3.2.md)** — Twenty / Lola tails up to v0.4 (OQ-23…OQ-25)

### v0.3.2 — task #1

- [x] Phase document + STATUS (this item)

### v0.3.2 — task #2

- [x] `PathArg`: Missing (`@Post()` → `/`) vs Unresolved (template/ident) — do not emit a false `route:METHOD /`
- [x] Unit nestjs 18; golden v0.1 / v0.2 / nest / fullstack / v0.3.1-pkg

### v0.3.2 — task #3

- [x] Same-file `const` + template from literals in `@Controller`/`@Get`/`@Post`; cross-file `ApiPath` — Unresolved (#4)

### v0.3.2 — task #4

- [x] Spike: `ApiPath` from the `twenty-shared/types` package, not same-file. C without code; v0.4 / tsc. A no longer lies with `/`

### v0.3.2 — task #5

- [x] http-client: `identifier({ url, method })` (including `apiClient<Dto>(…)`) + a static template without `${}`; interpolated skip
- [x] Unit `http_client` (10) + golden v0.1 / v0.2 / v0.3 / v0.3-http; precision slice without new CALLS
- [x] Live lola-front CALLS→route **35** (#7)

### v0.3.2 — task #6

- [x] `init` appends `.ctxspan/` to `.gitignore` (creates the file / append / skip if `.ctxspan` or `.ctxspan/` is already there)
- [x] Unit `ctxspan-config` + E2E `crates/ctxspan/tests/init.rs`; CONFIG.md

### v0.3.2 — task #7

- [x] lola-front force index: 1871 files, 6214 / **9442**, route 66, CALLS→route **35** (was 0)
- [x] Twenty slice: 3350 files, 12495 / 19207, **route 0** (no `POST /` collapse), gql 16 / RESOLVES 16

### v0.3.2 — task #8

- [x] `find` without substring: exact name / `%#Name` / `%.name` / `%::name`; `SignIn` ≠ `SignInUp` by design (OQ-25)

### v0.3.2 — task #9

- [x] `route-to-data gql:Query.barChartData` → `BarChartDataResolver.barChartData` → `BarChartDataService.getBarChartData`; the graphql extractor was not touched

### v0.3.2 — task #10

- [x] CONFIG.md: after a rebuild, Reload MCP (the process holds the old binary); `indexed_at` = the index, not the binary version

### Follow-up after v0.3.2 (live dogfood holes)

- [x] unique-name CALLS: `this.logger.error/warn` is not bound to the single `CommandLogger.error` (denylist; typed `CommandLogger.error()` remains)
- [x] OQ-23 C: unique `enum` / const object `ApiPath.x` in indexed files (without tsc / node_modules)
- [x] orval: hop identifier `getX`/`useGetX` → `component`/`hook` CALLS route (0.65)
- [x] client GraphQL: `gql` tagged + `useQuery`/`useMutation` → seed `gql:Query.field`
- [x] E2E `crates/ctxspan/tests/v032_tails.rs`

### v0.4 documentation

- [x] **[V0.4.md](V0.4.md)** — Sequelize, kafkajs, MCP multi-root, incoming `route_to_data` (Lola stack, not Prisma)

### v0.4 — task #1

- [x] Phase document + STATUS (this item)

### v0.4 — task #2

- [x] NODE_IDS: `topic:` + PUBLISHES/CONSUMES; Sequelize → `table:public.name` (no `model` kind); ADR-019
- [x] Nest literals: `kafkaClient.emit('…')`, `@EventPattern('…')`

### v0.4 — task #3

- [x] `ctxspan --config a.yaml --config b.yaml serve` / find / stats; graphs are not merged; `NodeRef.root` / `stats.graphs` when >1; MCP `root` filter
- [x] ADR-020; E2E `crates/ctxspan/tests/multi_graph.rs`

### v0.4 — task #4

- [x] `route_to_data`: outgoing + incoming CALLS; fullstack `RegisterForm`; live Lola `PublicModelProfilePage`

### v0.4 — task #5

- [x] crate `ctxspan-extract-sequelize`; `@Table` / `define` / `init`; `User.findAll` and `this.fooModel` → `Foo`/`FooEntity`
- [x] Live realtime-be: **11** `table:`, READS 33 / WRITES 22

### v0.4 — task #6

- [x] crate `ctxspan-extract-kafka`; send/subscribe + Nest emit/EventPattern
- [x] Live lola-core: **28** `topic:`, PUBLISHES 25 / CONSUMES 54; `user.created` publishers + mail/telegram/feed consumers

### v0.4 — task #7

- [x] `fixtures/v0.4-slice/` + `fixtures/golden/v0.4-orm-kafka.json`; E2E `v04_extractors` + `golden_v04_orm_kafka`
- [x] Regression v0.1 / v0.2 / v0.3-fullstack

### v0.4 — task #8

- [x] Dogfood Lola (numbers in "Last session")

### v0.4 — task #9

- [x] CONFIG.md: a second `--config` in mcp.json; `index`/`init`/`check` — one config

### v0.4.1 documentation

- [x] **[V0.4.1.md](V0.4.1.md)** — unique `KafkaTopics.x`, `@InjectModel` (Lola tails after v0.4)

### v0.4.1 — task #1

- [x] Phase document + STATUS (this item)

### v0.4.1 — task #2

- [x] kafkajs: unique `enum` / const object `Type.member` → topic (`send` / `subscribe` / `emit` / `@EventPattern`)
- [x] Ambiguous / bare ident / `${}` — skip

### v0.4.1 — task #3

- [x] sequelize: `@InjectModel(Class)` constructor param + class field → `this.prop` without the `Model` suffix
- [x] `this.fooModel` heuristic without regression

### v0.4.1 — task #4

- [x] Fixture v0.4-slice + golden `v0.4-orm-kafka.json`; E2E `v04_extractors` / `golden_v04_orm_kafka`

### v0.5 documentation

- [x] **[V0.5.md](V0.5.md)** — Prisma, Next.js, TypeORM, RabbitMQ, ClickHouse, Fastify, OpenAPI-only; do not start code without a checklist item

### v0.5 — task #1

- [x] Phase document + STATUS (this item)

### v0.5 — task #2

- [x] crate `ctxspan-extract-prisma`; `schema.prisma` → `table:` / `column:` + CONTAINS
- [x] `prisma.user.findMany` / `create` / `this.prisma.user` → READS/WRITES; ADR-021
- [x] Fixture `fixtures/v0.5-prisma/` + golden `v0.5-prisma.json`; E2E `v05_prisma` / `golden_v05_prisma`

### v0.5 — task #3

- [x] crate `ctxspan-extract-typeorm`; `@Entity` / `tableName` → `table:` / `column:` + CONTAINS
- [x] `getRepository(User).find()` / `save`; `@InjectRepository(User)` + `this.users.find()`; ADR-022
- [x] Fixture `fixtures/v0.5-typeorm/` + golden `v0.5-typeorm.json`; E2E `v05_typeorm` / `golden_v05_typeorm`

### v0.5 — task #4

- [x] crate `ctxspan-extract-nextjs`; App `route.ts`/`page.tsx` + Pages `pages/api` → `route:` + HANDLES
- [x] `[id]` → `:id`; route groups skip; layout/private/intercept skip; ADR-023
- [x] Fixture `fixtures/v0.5-nextjs/` + golden `v0.5-nextjs.json`; E2E `v05_nextjs` / `golden_v05_nextjs`

### v0.5 — task #5

- [x] crate `ctxspan-extract-rabbitmq`; amqplib `assertExchange`/`assertQueue`/`bindQueue` → exchange/queue/binding
- [x] `publish` / `sendToQueue` / `consume` → PUBLISHES/CONSUMES; BINDS; ADR-024
- [x] Fixture `fixtures/v0.5-rabbitmq/` + golden `v0.5-rabbitmq.json`; E2E `v05_rabbitmq` / `golden_v05_rabbitmq`

### v0.5 — task #6

- [x] crate `ctxspan-extract-clickhouse`; MergeTree DDL → `ch_table:` / `ch_column:` + CONTAINS; MV → `ch_mv:` + READS
- [x] `@clickhouse/client` `insert({ table })` / `query({ query })` → READS/WRITES; ADR-025 (not PG `table:`)
- [x] Fixture `fixtures/v0.5-clickhouse/` + golden `v0.5-clickhouse.json`; E2E `v05_clickhouse` / `golden_v05_clickhouse`

### v0.5 — task #7

- [x] crate `ctxspan-extract-fastify`; `get/post` + `route({ method, url })` → `route:` + HANDLES
- [x] `register(plugin, { prefix })`; ADR-026
- [x] Fixture `fixtures/v0.5-fastify/` + golden `v0.5-fastify.json`; E2E `v05_fastify` / `golden_v05_fastify`

### v0.5 — task #8

- [x] Spike: OpenAPI YAML/JSON `paths` → `route:` **without tsc**; HANDLES unique `operationId` → seed fn — also without tsc
- [x] The crate was **not written** (ADR-027): collisions with express/nest/next/fastify; there is no spec-only repo; orval is already v0.3.2

### v0.5 — task #9

- [x] embeddings / HTTP MCP / rename repo **closed without code** (ADR-028): not part of the stack graph; only on a separate request
- [x] Checklist [V0.5.md](V0.5.md) #1–#9 closed

### v0.3.1 documentation

- [x] **[V0.3.1.md](V0.3.1.md)** — the scope of the debt up to v0.4, "done" criteria, order #1–#22

### v0.3.1 — task #1

- [x] Phase document + STATUS (this item)

### v0.3.1 — task #2

- [x] `find_nodes` + `count_matching_nodes`: shared WHERE `id`/`name`, `%::name`, `%#name`, `%.name` (id and name)
- [x] MCP description: not "Find Rust symbols"; `fn:crate::foo`, `fn:file#Name`, `component:…#Name`
- [x] Unit `find_hash_suffix_and_class_method` (Rust `b`, `UserCard` without the name column, `getRoles` / `UserController.getRoles`)
- [x] E2E fullstack: `find RegisterForm` / `createUser` / `UserCard`

### v0.3.1 — task #3

- [x] express-routes: `app.use` / `router.use` literal + identifier; `Router()` / `express.Router()` + `export default`; default import `./` `../`
- [x] Prefixes transitively (`/v0` + `/user` + `/roles`); without a mount — the literal as before
- [x] Unit same-file / nested GeekyAnts-mini; E2E `index_express_mount_prefix`; `skips_app_use` without regression
- [x] OSS: `route:GET /v0/user/roles` + `route-to-data` → `UserController.getRoles`; `GET /roles` absent

### v0.3.1 — task #4

- [x] `process.env` at the module level → READS with `mod:` / `file:` from the seed
- [x] class method → `fn:file#Class.method` (not `#handle`)
- [x] Unit + E2E `env-usage LOG_LEVEL` / `NODE_ENV`; constructor without a fallback to the module
- [x] OSS: `env` **2**, READS **2**; `env-usage LOG_LEVEL` → `mod:src/providers/logger`; `NODE_ENV` → `Schema.handle`

### v0.3.1 — task #5

- [x] Simple-name CALLS are not resolved to an `fn` from `impl` (`drop(x)` ≠ `Drop::drop`)
- [x] The `fn` node from impl remains; free `fn drop()` and `std::mem::drop` without regression
- [x] Unit `prelude_drop_does_not_call_impl_drop` / `free_fn_drop_still_resolves`; `v0.1-rust.json` exit 0
- [x] N-10 closed in OPEN_QUESTIONS

### v0.3.1 — task #6

- [x] Impl method: `fn:crate::mod::Type.method`, `name` `Type.method`; kind `fn`
- [x] Free `fn drop` and `impl Drop { fn drop }` — different ids; `drop(G)` without CALLS to `G.drop`
- [x] CALLS from the method body: src `fn:demo::S.m`; golden `fn:rust_mini::S.m`
- [x] NODE_IDS fixed; there is no trait in the id

### v0.3.1 — task #7

- [x] Unique `recv.m()` / `Type::method` → CALLS to `fn:…::Type.method` (confidence 0.85)
- [x] Two types with the same method name → no edge; free path / `std::mem::drop` without regression
- [x] Golden `negative_method` → `S.m`; `v0.1-rust.json` exit 0

### v0.3.1 — task #8

- [x] Unique `obj.foo()` / `this.foo()` / `obj?.foo()` → CALLS to `fn:file#Class.method` (confidence 0.85)
- [x] `User.save()`: first unique `#User.save`, otherwise unique `.save`; two classes with `foo` → no edge
- [x] Free `helper()` / import without regression; subscript/computed — skip
- [x] Unit unique/optional/ambiguous; `golden_fullstack` + v0.1/v0.2 regression exit 0

### v0.3.1 — task #9

- [x] `import` from `@/…` → IMPORTS to the real `mod:` / `fn:` / `class:` (file id, not alias)
- [x] Nearest `tsconfig.json`: `paths` + `baseUrl`; JSONC; relative `extends`; `'pg'` without an edge
- [x] Unit alias / CALLS through an alias / JSONC / extends / no tsconfig; golden fullstack + v0.1/v0.2 exit 0

### v0.3.1 — task #10

- [x] Bare `'pg'` / `'@nestjs/common'` / `'lodash/fp'` → `pkg:name` + IMPORTS with `mod:`
- [x] Without `node_modules` / version / `fn` from the package; `@/` without a mapping — not a package
- [x] Fixture `import pg from 'pg'`; golden **`v0.3.1-pkg.json`**; unit + E2E; v0.1/v0.2/fullstack exit 0

### v0.3.1 — task #11

- [x] `class Admin extends User` → EXTENDS to a unique `class:` (same-file, otherwise exactly one `#Name`); confidence 0.90
- [x] `implements User` (class in the seed) → IMPLEMENTS; `IFoo` without a class / two `User` / `React.Component` — no edge
- [x] Second pass after all classes; `neighbors` default kinds + EXTENDS; no `interface` kind
- [x] Unit same-file / cross-file / ambiguous / implements / Component; `golden_fullstack` + v0.1/v0.2 + `v0.3.1-pkg` exit 0

### v0.3.1 — task #12

- [x] `setGlobalPrefix(ident)` → prefix, if the same file has a `const`/`let`/`var` with a string literal
- [x] Import from another file / `config.api` / `process.env` — no prefix
- [x] Literal `setGlobalPrefix('api')` without regression; unit + `golden_fullstack` / nestjs + v0.1/v0.2 + `v0.3.1-pkg` exit 0

### v0.3.1 — task #13

- [x] `@Subscription()` / `'custom'` → `gql:Subscription.*` RESOLVES; schema `type Subscription` → DEFINES
- [x] Apollo `resolvers: { Query: { users: fn } }` and `const resolvers = …` → unique seed `fn`; arrow / `User:` / ambiguous — skip
- [x] Unit + `golden_fullstack_graphql` / fullstack + v0.1/v0.2 + `v0.3.1-pkg` exit 0

### v0.3.1 — task #14

- [x] `component={UserCard}` PascalCase identifier → RENDERS parent → unique `component:` (0.85)
- [x] `React.lazy(() => import('./X'))` / `lazy` from `'react'` + `<Card />` or `component={Card}` → unique component in the module
- [x] lowercase / string / html / HOC without JSX/`component={}` / missing module — skip
- [x] Unit + `golden_fullstack` / react + v0.1/v0.2 + `v0.3.1-pkg` exit 0

### v0.3.1 — task #15

- [x] `dependent_paths`: BFS over CALLS/IMPORTS to a fixpoint; cycles skip; kinds without EXTENDS/HANDLES
- [x] Unit: IMPORTS chain A←B←C, changing C → A and B
- [x] E2E TS re-export: `export { leaf } from './c'`; the second index includes A; 1-hop without regression
- [x] Golden v0.1-rust / v0.2-blast-radius / v0.3-fullstack / v0.3.1-pkg exit 0
- [x] #18 semantic — spike, closed without code (see below)

### v0.3.1 — task #16

- [x] US-1.2: measurement of the second `index` on an **unchanged** `fixtures/rust-mini` and `fixtures/data-slice`
- [x] Isolated work dir (`init` + cold + skip); 5 runs, median; CLI Instant (`as_millis`) and wall (`python` `perf_counter`; `/usr/bin/time -p` on macOS gives 0.00/0.01 s — useless)
- [x] The skip path is already without extractors (`indexed 0`); our Instant: discover + BLAKE3 + sqlite open/schema + counts. There is nothing to rewrite in the indexer
- [x] **5% wall is unreachable** on a tiny fixture: skip CLI 1–4 ms, process start ~3–4 ms; 5% of cold would be &lt; 1 ms

Metrics 2026-08-28 (laptop, isolated dir, median of 5 runs):

| Fixture | Binary | Cold CLI / wall | Second `index` CLI / wall | Skip | CLI% | wall% |
|---------|--------|-----------------|---------------------------|------|------|-------|
| rust-mini (3 files, 23/32) | debug | **8 / 11.9 ms** | **3 / 7.0 ms** | 3 | 38% | 59% |
| data-slice (9 files, 35/36) | debug | **14 / 17.3 ms** | **4 / 8.1 ms** | 9 | 29% | 47% |
| rust-mini | release | 4 / 7.3 ms | 1 / 4.4 ms | 3 | 25% | 60% |
| data-slice | release | 9 / 11.6 ms | 2 / 5.4 ms | 9 | 22% | 47% |

Process start (wall − CLI) ~3–4 ms on cold and skip. v0.2 #12: data-slice debug 16→3–4 ms (~19%); now 14→4 ms — the same order.

### v0.3.1 — task #17

- [x] tsc / language service **closed without code**
- [x] Reason: heuristics #8–#10 were enough (unique TS method CALLS, tsconfig `paths`, bare IMPORTS `pkg:name`); fixtures and goldens pass without tsc
- [x] No tsc / swc / Rust bindings to the TypeScript compiler were added; #18–#22 not started
- [x] [EXTRACTORS.md](EXTRACTORS.md): tsc is not needed after #8–#10; optional v0.4 backlog

### v0.3.1 — task #18

- [x] Semantic invalidation **closed without code** (spike)
- [x] Reason: a signature/type change without a rename is **not** invalidation; without rust-analyzer/tsc there are no types — nothing to build from
- [x] Incremental stays BLAKE3 hash + transitive CALLS/IMPORTS (#15); rust-analyzer / tsc not added
- [x] #19–#22 not started; ADR-017, [N-11](OPEN_QUESTIONS.md#n-11-semantic-invalidation---v031-18)

### v0.3.1 — task #19

- [x] OQ-22: **closed / deferred without code** A/B/C (incremental serve / snapshot / lazy)
- [x] Reason: thresholds not met — edges ≪ 500k / 1M / 5M, serve cold ≪ 5 s
- [x] graph-ai after `index .`: **1343** nodes / **2419** edges
- [x] MCP stdio **without** a ready line; debug `ctxspan serve` + NDJSON `initialize` → first JSON-RPC: median **14 ms** (5 runs). `GraphSession::open` (SQLite → petgraph, the `serve` path to stdio): median **8.3 ms**. RSS **12 MiB**
- [x] There was no GeekyAnts clone on disk — we did not clone it. #12: **587** edges, cold index **0.22 s**
- [x] B/C code was not written; reopen when dogfooding crosses the thresholds. ADR-018, [OQ-22](OPEN_QUESTIONS.md#oq-22-scaling-serve--full-load-vs-lazy-graph--v031-19)
- [x] #20–#22 at the time #19 was closed had not started; #20 — see below

### v0.3.1 — task #20

- [x] OSS [boyd999/starter-react-nest](https://github.com/boyd999/starter-react-nest) (shallow clone **outside** git graph-ai: `/tmp/ctxspan-oss-nest-react-starter`; `.ctxspan/` not in graph-ai)
- [x] Criterion: `stats` **`route` 1** + **`component` 1** (both ≥ 1)
- [x] `route-to-data GET /health` → `fn:apps/api/src/app.controller.ts#AppController.health`, provenance `nestjs-routes`
- [x] The first clone [nestjs/typescript-starter](https://github.com/nestjs/typescript-starter) is also fine (`route` 1, without React/`component`); for #20 nest+react was recorded
- [x] Follow-up (does not reopen #20): live OSS [twentyhq/twenty](https://github.com/twentyhq/twenty) (CRM Nest+React), not a starter — see the last session

Metrics 2026-08-28 (debug `ctxspan`, laptop):

| Graph | Cold `index` | `stats` |
|------|----------------|---------|
| OSS starter-react-nest | **96 ms** (16 files → 69 nodes / 81 edges) | `route` **1**, `component` **1**, HANDLES **1**, `pkg` 21, `fn` 8 |
| OSS typescript-starter (first clone) | **47 ms** (8 files → 33 nodes / 45 edges) | `route` **1**, HANDLES **1**; no `component` |

`find App` → `component:apps/web/src/App.tsx#App`. `fetch('/api/health')` in App does **not** CALL `route:GET /health` (the literal `/api/health` ≠ `/health`) — prefix/proxy outside the fullstack slice; on the slice URL-matching is **100%** (#21).

### v0.3.1 — task #21

- [x] Precision of RENDERS / URL-matching on an **isolated** `index fixtures/fullstack-slice` (9 files → **42** nodes / **54** edges). Ground truth — the sources, not the golden (subset). The extractor and fixture were **not** changed: already ≥ 70%
- [x] `ctxspan check fixtures/golden/v0.3-fullstack.json` — **OK** (exit 0)
- [x] RENDERS **100%** precision / **100%** recall. URL-matching **100%** / **100%**. Combined **100%**

Ground truth (sources):

| Category | Expected true edges |
|-----------|----------------------|
| RENDERS | `RegisterForm` → `UserCard` (`<UserCard />` in `RegisterForm.tsx`). `UserCard` renders only `<div>` — html, there should be no edge |
| URL-matching | `fetch('/api/users', { method: 'POST' })` → CALLS `route:POST /api/users`. No fetch/axios for GET / Nest `/users` / gql |

Fact (SQLite + CLI `neighbors` / `callees`):

| Category | TP | FP | FN | Precision | Recall |
|-----------|----|----|----|-----------|--------|
| RENDERS | 1 (`RegisterForm` → `UserCard`, react-components 0.85) | 0 (no RENDERS on `div` / html) | 0 | **100%** | **100%** |
| URL-matching (`http-client` CALLS → seed `route`/`gql`) | 1 (`RegisterForm` → `route:POST /api/users`, 0.70) | 0 (no CALLS to `GET /api/users/:id`, `POST /users`, `GET /users/:id`, `gql:Query.users`, `gql:Mutation.createUser`) | 0 | **100%** | **100%** |
| Combined | 2 | 0 | 0 | **100%** | **100%** |

Not URL-matching: typescript-core CALLS `fn:…#RegisterForm` → `fn:…#useAuth` (a hook call, not fetch).

### v0.3.1 — task #22

- [x] `stats`: `indexed_at` = MAX(file_hashes.indexed_at), `index_age_seconds` = now − indexed_at; omit if hashes are empty
- [x] `callers` / `callees`: `confidence` from the CALLS edge (find without fake confidence)
- [x] `find`: `fn_role` `method` / `free` for kind `fn` (last segment `#` / `::`)
- [x] MCP descriptions: index age; confidence on CALLS; short name → look at `fn_role`
- [x] Unit query + E2E CLI `stats` / `callers` / `find` on rust-mini; golden v0.1/v0.2/v0.3 additive

### v0.3 — task #1

- [x] Crate **`ctxspan-extract-express`** + `ExpressRoutesExtractor` (`express-routes`)
- [x] `app.get/post/put/delete/patch(path, handler)` and `router.route(path).get(handler)` → `route:METHOD path` + HANDLES
- [x] Handler from the seed `fn:*` (after typescript-core); path — a string literal starting with `/`
- [x] CLI: extractor after env-vars
- [x] Unit in the crate + E2E `express_routes.rs` (indexer + CLI)

### v0.3 — task #2

- [x] **`fixtures/fullstack-slice/`** — migrations `users`, `src/users.ts` (pg query), `src/app.ts` (Express `app.post/get`)
- [x] Golden subset **`fixtures/golden/v0.3-express.json`** (route + HANDLES)
- [x] E2E `golden_fullstack_express.rs` + `route-to-data POST /api/users` → createUser + `column:public.users.user_id` + provenance `express-routes`

### v0.3 — task #3

- [x] Crate **`ctxspan-extract-nestjs`** + `NestJsRoutesExtractor` (`nestjs-routes`)
- [x] `@Controller` + `@Get/@Post/@Put/@Patch/@Delete` → `route` + HANDLES to `fn:file#Class.method`
- [x] `setGlobalPrefix('…')` (literal); skip `@Query` / `@Mutation` / `@Resolver`
- [x] CLI after express-routes; `fixtures/fullstack-slice/src/users.controller.ts`
- [x] Golden **`v0.3-nestjs.json`** + E2E `golden_fullstack_nestjs.rs` + `route-to-data POST /users`

### v0.3 — task #4

- [x] Crate **`ctxspan-extract-graphql`** + `GraphqlExtractor` (`graphql`)
- [x] Nest `@Query` / `@Mutation` → `gql:Query.name` / `gql:Mutation.name` + RESOLVES to `fn:file#Class.method` (0.90)
- [x] Schema-first: discover `.graphql`/`.gql`; `type User` → `gql_type:User`; fields of `type Query` → `gql:Query.*` + DEFINES
- [x] `route_to_data` default kinds + RESOLVES; CLI after nestjs-routes
- [x] Fixture `users.resolver.ts` + `schema.graphql`; golden **`v0.3-graphql.json`**; `route-to-data gql:Query.users`

### v0.3 — task #5

- [x] Crate **`ctxspan-extract-react`** + `ReactComponentsExtractor` (`react-components`)
- [x] PascalCase + JSX → `component:file#Name`; class `extends Component`; `const Name = () =>`
- [x] Custom `useXxx` → `hook:file#useXxx`; built-in `useState`/`useEffect` — skip
- [x] RENDERS (0.85 explicit / 0.70 `&&`) and USES_HOOK (0.85); `component={…}` — skip
- [x] `blast_radius` default kinds + RENDERS / USES_HOOK / RESOLVES; CLI after graphql
- [x] Fixture RegisterForm / UserCard / useAuth; golden **`v0.3-react.json`**; `references` UserCard → RENDERS

### v0.3 — task #6

- [x] **`HttpClientExtractor`** (`http-client`) in `ctxspan-extract-ts` — no new crate
- [x] `fetch(literal)` GET / `{ method: 'POST' }`; `axios.get/post/put/delete/patch`
- [x] CALLS to the seed `route:METHOD path` (exact match) or `gql:*` by name; confidence 0.70
- [x] Caller: `component:file#Name` if in the seed, otherwise `fn:`
- [x] CLI after react-components; fixture `fetch('/api/users', { method: 'POST' })`
- [x] Golden **`v0.3-http.json`**; `callees` RegisterForm → `route:POST /api/users` + provenance `http-client`

### v0.3 — task #7

- [x] Golden **`v0.3-fullstack.json`**: UI → Express/Nest/GraphQL → handler → `column:public.users.user_id`
- [x] Killer: RegisterForm CALLS `route:POST /api/users` HANDLES createUser WRITES column
- [x] E2E `golden_fullstack.rs`: `check` + `blast_radius column:…user_id` → RegisterForm / route / `gql:Query.users` + provenance
- [x] `route_to_data gql:Query.users` — already #4, not duplicated

### v0.3 — task #8

- [x] express-routes: last handler `wrapper(Class.method)` / `Class.method` (GeekyAnts otherwise 0 HANDLES)
- [x] Dogfooding [GeekyAnts/express-typescript-postgres](https://github.com/GeekyAnts/express-typescript-postgres) (clone outside git): **11** `route` + HANDLES; `route-to-data GET /roles` → `UserController.getRoles`
- [x] README v0.3: extractors, fullstack-slice `route-to-data`, limitations (mount path)

Metrics 2026-08-17 (debug `ctxspan`, laptop):

| Graph | Cold `index` | Second `index` (unchanged) | `stats` |
|------|----------------|----------------------------|---------|
| OSS express-typescript-postgres | **351 ms** (81 files → 527 nodes / 598 edges) | 24 ms (skipped 81, ~7% cold) | `route` **11**, HANDLES **11**, `column` 245, `table` 20, `migration` 28; no `env` / `collection` |
| `fixtures/data-slice` (v0.2) | ~16–20 ms | 3–4 ms | `route` 2 (Axum) |

OSS `route-to-data GET /roles` → `fn:src/controllers/user.ts#UserController.getRoles`, provenance `express-routes`. The path is the literal `/roles`, without the mount `/user` (backlog). No column: there are no SQL literals `query("…")`.

### v0.2 — task #1

- [x] SQLite schema **v2**: `file_hashes`, `idx_nodes_path`, migration v1→v2
- [x] Incremental `index` (BLAKE3 content hash, skip unchanged)
- [x] `index --force` — full rebuild
- [x] Config `index.incremental` (default `true`)
- [x] `ExtractContext` seed + `RustExtractor` CallIndex from unchanged files
- [x] E2E `incremental.rs` + unit tests store/indexer; golden v0.1 without regressions

### v0.2 — task #1.1

- [x] `GraphStore::dependent_paths` — incoming CALLS/IMPORTS to changed paths (1 hop)
- [x] `to_index = hash_changed ∪ dependents`; file_hashes only for hash-changed
- [x] Tests: `store`, `invalidation.rs` (rename callee, wrapper, CLI)

### v0.2 — task #2

- [x] Crate **`ctxspan-extract-sql`** + `SqlMigrationsExtractor` (`sql-migrations`)
- [x] Parsing `CREATE TABLE`, `ALTER TABLE ADD COLUMN` → `migration` / `table` / `column`, DEFINES, CONTAINS
- [x] `discover::sql_files` + mixed plan (`.rs` + `.sql`)
- [x] Multi-extractor persist (`source_extractor` per crate)
- [x] CLI: `RustExtractor` + `SqlMigrationsExtractor`; tests `sql_migrations.rs`

### v0.2 — task #3

- [x] **`fixtures/data-slice/`** — migrations only (`users`, `orders`, ALTER ADD COLUMN)
- [x] Golden subset **`fixtures/golden/v0.2-sql-migrations.json`** (DEFINES/CONTAINS)
- [x] E2E `golden_data_slice.rs`: `index fixtures/data-slice` + `check`

### v0.2 — task #4

- [x] Crate **`ctxspan-extract-ts`** + `TypeScriptExtractor` (`typescript-core`)
- [x] tree-sitter TS/TSX/JS: `mod`, `fn`, `class`, `IMPORTS`, `CALLS`, `DEFINES`
- [x] `discover::typescript_files` + mixed plan (`.rs` + `.sql` + `.ts`/`.js`)
- [x] CLI: `RustExtractor` + `SqlMigrationsExtractor` + `TypeScriptExtractor`
- [x] Unit tests in the crate + E2E `typescript_core.rs`

### v0.2 — task #5

- [x] Indexer: accumulation of `seed_nodes`/`seed_edges` between extractors in one run
- [x] **`pg-queries`** in `ctxspan-extract-sql`: `PgQueriesExtractor`, TS/JS `pool.query('…')` → READS/WRITES to table/column (filtered by seed)
- [x] Crate **`ctxspan-extract-mongo`** + `MongoQueriesExtractor` (`mongodb-queries`): `.collection('…')` + find/insert → READS/WRITES, nodes `collection:*`
- [x] CLI: order Rust → sql-migrations → typescript-core → pg-queries → mongodb-queries
- [x] `fixtures/data-slice/` + TS (`users.ts`, `getUser.ts`, `mongo.ts`) + golden **`v0.2-pg-mongo.json`**
- [x] Unit + E2E: `pg_queries.rs`, `mongo_queries.rs`, `golden_data_slice_pg_mongo.rs`

### v0.2 — task #6

- [x] `discover::env_example_files` + inclusion in `indexer::plan`
- [x] Crate **`ctxspan-extract-env`** + `EnvVarsExtractor` (`env-vars`)
- [x] TS: `process.env.X` / `process.env['X']` → READS (fn→env); Rust: `std::env::var("X")` / `env::var("X")`
- [x] `.env.example` → nodes `file:*`, `env:*`, edges DOCUMENTS
- [x] CLI: 6 extractors (env-vars after mongodb-queries)
- [x] `fixtures/data-slice/` + `.env.example`, `src/config/auth.ts` + golden **`v0.2-env.json`**
- [x] Unit + E2E: `env_vars.rs`, `golden_data_slice_env.rs`

### v0.2 — task #7

- [x] `AxumRoutesExtractor` (`axum-routes`) in `ctxspan-extract-rust`
- [x] `.route("/path", get|post|put|delete|patch(handler))` → node `route:METHOD path`, edge HANDLES → seed `fn:*`
- [x] CLI: 7 extractors (axum-routes right after rust-core)
- [x] `fixtures/data-slice/` + `Cargo.toml` / `src/main.rs` + golden **`v0.2-axum.json`**
- [x] Unit + E2E: `axum.rs`, `axum_routes.rs`, `golden_data_slice_axum.rs`

### v0.2 — task #8

- [x] `MemoryGraph::blast_radius` — incoming BFS, default kinds READS/WRITES/CALLS/HANDLES
- [x] Query API + `GraphSession`: `BlastRadiusResponse` (`origin`, `summary: possibly_affected: N nodes`, `partial`)
- [x] CLI `ctxspan blast-radius NODE` + MCP tool `blast_radius`
- [x] E2E `blast_radius.rs` on data-slice: column→fn, rust fn→route, collection→fn
- [x] Full chain column → rust fn → route in one subgraph (#10)

### v0.2 — task #9

- [x] `GraphQuery::env_usage` — incoming READS + DOCUMENTS; JSON without env values
- [x] `MemoryGraph::route_to_data` — outgoing BFS, default HANDLES/CALLS/READS/WRITES
- [x] CLI `env-usage` / `route-to-data` + MCP tools
- [x] E2E data-slice: `JWT_SECRET` → verifyToken (without `changeme`); `POST /api/users` → create_user

### v0.2 — task #10

- [x] `PgQueriesExtractor`: SQL literals in `.rs` (`query("…")` / `.query("…")`), not sqlx macros
- [x] data-slice Axum handlers: INSERT/SELECT on `users.user_id`
- [x] Golden **`v0.2-blast-radius.json`** + E2E `golden_data_slice_blast_radius.rs`
- [x] `blast_radius column:public.users.user_id` → rust fn + `route:POST /api/users`

### v0.2 — task #11

- [x] Query API: `provenance.extractor` on edges (`blast_radius`, `route_to_data`, `neighbors`, `references`)
- [x] petgraph/store read `source_extractor` from SQLite (the column already existed)
- [x] `BlastRadiusResponse.advisory`; `partial: true` on truncation (US-8.2)
- [x] E2E: JSON `blast-radius` contains `pg-queries`; `route-to-data` — `axum-routes`

### v0.2 — task #12

- [x] Dogfooding [GeekyAnts/express-typescript-postgres](https://github.com/GeekyAnts/express-typescript-postgres) (clone outside git, do not commit `.ctxspan/`)
- [x] README v0.2: CLI (`blast-radius`, `env-usage`, `route-to-data`, `--force`), MCP 9 tools, data-slice example
- [x] OQ-22: thresholds A/B/C **not** met — we do not do incremental `serve`

Metrics 2026-08-17 (debug `ctxspan`, laptop):

| Graph | Cold `index` | Second `index` (unchanged) | `stats` |
|------|----------------|----------------------------|---------|
| OSS express-typescript-postgres | **218 ms** (81 files → 516 nodes / 587 edges) | 20 ms (skipped 81, ~9% cold) | `column` 245, `table` 20, `migration` 28; **no** `env` / `collection` |
| `fixtures/data-slice` | 16 ms indexer / ~20 ms wall | 3–4 ms indexer (skip 9 files) | `column` 5, `collection` 1, `env` 1, `route` 2 |

OSS `blast-radius column:public.error_log.id` — only the column (no READS/WRITES: no SQL literals `query("…")`; Express HANDLES — v0.3). `env-usage` empty: `process.env` at the module / class method level, no `.env.example`. The full `column`+`collection`+`env` slice — on data-slice.

OQ-22: 587 edges, cold index 0.22 s → trigger A (cold serve &gt; 5 s with &lt; 500k edges) not met.

### v0.2 documentation

- [x] **[V0.2.md](V0.2.md)** — scope, "done" criteria, order of work (v0.1 style)

---

## In progress

Checking v0.10.0 on real repositories is closed: P-18…P-36 are implemented, a re-check on the same repos produced a plateau (no critical/large findings) — §7 of [PRODUCT_REVIEW_2026-12-05.md](PRODUCT_REVIEW_2026-12-05.md). P-11 from the spike (NO-GO) was moved into implementation as part of P-24: `this._model`, inherited CRUD and Mongoose fields work on dmp-backend. P-37 (GraphQL root operations) was pulled forward before v0.10.1 as a correctness fix of the shipped API layer and is done in the working tree — [ADR-034](KNOWLEDGE_BASE.md#adr-034-graphql-gql-nodes-are-root-operations-nested-resolvers-are-attached-not-promoted-p-37).

Open tails (non-blocking): ClickHouse tables from `@aggregion/sql-builders` are not extracted (the SQL is assembled at runtime); 2 routes are honestly `no_data` (health/static) and 2 — `external`, 5 routes — `test_fixture`; after P-37 the backend `gql` picture is 125 roots of which 23 reach data ≤3 hops and 102 do not: 70 external (auth-service/MDA), 14 CRUD-only namespaces (P-38), 12 event-driven subscriptions (by design), 4 deeper than 3 hops and 2 static-catalog resolvers without CALLS; 14 collection holes — models that the code does not read; operations with a shared root field are addressed via `gql_op`/`ALIASES` (270 on the frontend); the frontend extractor misses a real `Query.analytics` document and keeps a `gql:Query.const` false positive; Sequelize column edges; env-impact noise at depth 3; the P-13 perf goal (4–5×) was not reached; the real PR run of P-05 and the P-14 publication.

[GAPS.md](GAPS.md): a line is written where there is a tree-sitter node. SQL migrations, the Prisma schema, ClickHouse `.sql`, GraphQL typedef and `.env.example` remain without a line. A node with a single static edge still looks complete. The OpenAPI client is not linked to the server (partially covered by `http_call` from P-09). §6 only by a separate decision.

Graph page plan: [VISUALIZE.md](VISUALIZE.md) — slice 3 (impact overlay/path/callers) implemented in P-08.

---

## Next

1. **P-05/P-14** — external checks: a real PR with live `gh`, tag v0.10.1, tap/bucket/ghcr, macOS/Windows installers.
2. **P-12 Go**, **P-15 OpenAPI**, **P-17 usage log** — only on confirmed demand (that is how they are marked in the backlog).
3. **P-13 follow-up** — a shared parse-cache (another ~1.5–2×); RSS 2.0× vs the 1.5× goal.
4. **ClickHouse** — extracting tables from `@aggregion/sql-builders`/dynamic SQL (currently `ch_table` in dmp-backend = 0).
5. **P-38 CRUD bindings, then field-level GraphQL only on demand** — generic `get`/`list` per namespace; `gql_field`/selection paths only after a concrete precision request (ADR-034 revisit trigger).
6. **Frontend GraphQL tails** — the missed `Query.analytics` document and the `gql:Query.const` false positive (both pre-existing, 1 of 115 each); decide whether to log them as a separate item.

No embeddings / HTTP MCP / tsc / OQ-22 / new phases without an explicit request. Distribution: `scripts/install.sh`/Homebrew/Scoop/Docker, `ctxspan setup`, `ctxspan upgrade`. A local build of the five files — `scripts/build-binaries-macos.sh` (macOS), `scripts/build-binaries-ubuntu.sh` (Ubuntu/Linux), `scripts/build-binaries-windows.ps1` (Windows).

---

## Decisions (brief)

| Topic | Decision |
|------|---------|
| GraphQL `gql` identity | Root operation field only; nested resolvers are attached to it with `RESOLVES`, never promoted to root ids; subscriptions and computed keys are part of the same contract. [ADR-034](KNOWLEDGE_BASE.md#adr-034-graphql-gql-nodes-are-root-operations-nested-resolvers-are-attached-not-promoted-p-37) |
| v0.1 baseline | Closed; v0.1 golden and CLI without regressions in v0.2 |
| Fixture v0.2 | `fixtures/data-slice/` + subset goldens; full `v0.2-blast-radius.json` ✅ (#10) |
| Incremental | BLAKE3 hash; schema v2; invalidation **transitively** over CALLS/IMPORTS (re-export, 2+ hop) ✅ #15 |
| Incremental US-1.2 5% | On rust-mini/data-slice **unreachable** (process ~3–4 ms, skip 1–4 ms). Skip without extractors. Indexer untouched. ✅ #16 |
| Incremental semantic | A signature/type change without a rename is **not** invalidation. Without a compiler we do not do it. ✅ #18 closed without code; v0.4+ with rust-analyzer/tsc |
| OQ-22 serve scale | Full load. Thresholds A/B/C not met (graph-ai 2419 edges / serve 14 ms; GeekyAnts 587). No snapshot/lazy code. ✅ #19 closed / deferred |
| sql-migrations | CREATE/ALTER ADD heuristics; pg-queries ✅ (#5) |
| Extractors v0.2 | ts (#4), sql (#2–5), mongo (#5), env (#6); Axum HANDLES in rust ✅ (#7) |
| Killer question | blast_radius on column/collection — [SCENARIOS §4](SCENARIOS.md) |
| v0.1.1 backlog | N-10 drop() ✅ #5; impl fn id ✅ #6; Rust method CALLS ✅ #7 |
| typescript-core backlog v0.3+ | Method CALLS unique-name ✅ #8; path aliases (`@/…`) ✅ #9; bare `IMPORTS` `pkg:name` ✅ #10; EXTENDS/IMPLEMENTS unique class ✅ #11; tsc — #17 closed without code (the heuristics were enough); see [V0.2.md](V0.2.md) |
| TS EXTENDS | child → parent; unique `class:` in the seed; `interface` is not a kind; `React.Component` / member — skip; 0.90 |
| v0.2 closed as a phase | #1–#12 done; the 5% / OQ-22 tail does not block v0.3; Express HANDLES = v0.3 |
| Scope v0.3 | [V0.3.md](V0.3.md): Express, NestJS, GraphQL, React, fetch/axios → route/gql |
| express-routes | `app.get/post` + `router.get`; last handler identifier / `Class.method` / `wrapper(Class.method)`; mount: literal `use` + default export Router, transitive join (`/v0/user/roles`) |
| nestjs-routes | `@Controller` on an export class; HTTP decorators are neighbors of the method in class_body; handler `Class.method`; `@Query` — graphql; `setGlobalPrefix` literal or same-file ident |
| graphql | Nest `@Query/@Mutation/@Subscription` → RESOLVES; schema Query/Mutation/Subscription; Apollo `resolvers` map identifier → unique `fn`; graphql-js `resolve: factory(...)` → RESOLVES to the factory function (its closure CALLS are attributed to it) |
| react-components | PascalCase+JSX → component; custom useXxx → hook; RENDERS (`<Cmp />`, `component={PascalCase}`, `React.lazy`); html/lowercase/string/`HOC` without JSX — skip |
| http-client | fetch/axios literal **or** static template; identifier `{ url, method }` (orval); unique `*Document` cross-file; interpolated skip; 0.70 |
| golden fullstack | `v0.3-fullstack.json` = union of layers + READS/WRITES; `blast_radius` of the column → RegisterForm (depth 3) |
| Scope v0.3.1 | [V0.3.1.md](V0.3.1.md): stack debt; #17–#19 without code; Prisma/Kafka/Next.js — no |
| Scope v0.3.2 | [V0.3.2.md](V0.3.2.md): Twenty/Lola tails; closed 2026-08-28 |
| Scope v0.4 | [V0.4.md](V0.4.md): Sequelize + kafkajs (Lola), MCP multi-root, incoming `route_to_data`; **not** Prisma/Next; checklist closed 2026-08-30 |
| Scope v0.4.1 | [V0.4.1.md](V0.4.1.md): unique `KafkaTopics.x`; `@InjectModel`; checklist closed 2026-08-30 |
| Scope v0.5 | [V0.5.md](V0.5.md) closed 2026-08-30: #2–#7 code; #8 spike without a crate; #9 without code |
| Scope v0.6 | [V0.6.md](V0.6.md) checklist #1–#8 closed 2026-08-30: P0 freshness/coverage/measurement/route path; P1 CH/Mongo/Apollo; not embeddings |
| Scope v0.8 | [V0.8.md](V0.8.md) closed 2026-08-31: live large stacks; redux slice; CH in `.rs` |
| Home yaml | `~/.ctxspan/ctxspan.yaml`; no `languages`; graph.db in the repo; walk-up does not take the home yaml as `$HOME`. ADR-031 |
| watch | `ctxspan watch`: the first incremental index, then `notify` and a repeat after 400 ms. Ignores `.ctxspan/`, `.git`, `target`, `node_modules`. No git hook |
| span | Anchors: backtick, `METHOD /path`, `env` with `_`, relative path, node id, and CamelCase/snake_case names without a backtick (`CrudService`, `save_user`). `route`/`gql` → `route_to_data`, otherwise `blast_radius`; for `env` also `documented_in`. No anchor or no node — empty stdout. Budget 40 (max 200). There are no strings in the graph, only `path` in the package |
| OpenCode plugin | `.opencode/plugins/ctxspan.ts`. v2: `prompt` + `context` + `compaction`. v1.18.29+: `server()`. The package only in system, the user text is not rewritten. Empty stdout (code 0) — add nothing. No binary, no graph, non-zero code — one line in system and stderr |
| setup | `ctxspan setup`: a copy of the binary in the user bin, PATH, the plugin `~/.config/opencode/plugins/ctxspan.ts` with an absolute path, `mcp.servers.ctxspan` in the global OpenCode config (`protocol: legacy`, `codemode: false`). Directory — `$XDG_CONFIG_HOME/opencode` or `~/.config/opencode`. If `opencode.jsonc` exists, the server is written into it and the comments remain; otherwise into `opencode.json`. `index` without `.ctxspan/` creates it |
| Host today | Users run MCP under different models and harnesses. The product shell is currently OpenCode only (the plugin runs before the model). Cursor rules (`alwaysApply`) do not apply to this distribution |
| Nest object Controller | `@Controller({ path: 'lit' })` → literal path; `version` is not in the id |
| CJS Express | `exports.fn =` → `fn:`; `require('./x').method` HANDLES |
| Apollo gql const | unique `export const Name = gql` without the Document suffix; `${}` skip |
| Mongo unique model | unique `mongoose.model('User')` → `User.find*` in any file |
| Serve petgraph reload | SQLite is the source of truth; petgraph is a cache; reload if MAX(indexed_at) ≠ at load. ADR-029. Not OQ-22 lazy |
| Dual `route:` path | the node `path` is from the first extractor; HANDLES multi. ADR-030 |
| Mongo mongoose | `model`/`Schema` `{ collection: 'lit' }` or the model name as-is (no pluralization); unique in-file `User.find()`; ident / `collection(name)` / `${}` skip |
| ClickHouse | `ch_table`/`ch_column`/`ch_mv`, not `table:public.`; DB `default`; `this.member.query` + `command` DDL literal MergeTree; ident/`${}` skip; sql-migrations skip MergeTree |
| Fastify | `route:` + HANDLES like Express; `register` prefix; ident/anon skip; files with `import`/`require('express')` are not parsed |
| OpenAPI-only | spike without a crate: YAML→route without tsc is possible; dual `route:` with HTTP extractors |
| Sequelize | `@Table`/`tableName` → `table:public.x`; `Class.method` and `this.fooModel` → `Foo`/`FooEntity`; `@InjectModel(Class)` on param/field; no pluralization |
| TypeORM | `@Entity`/`name`/`tableName` → `table:` + `@Column` → `column:`; `getRepository(Class)` / `@InjectRepository`; without a name — the class name; ident skip |
| Next.js | `app/**/route.ts` export GET/POST + `page.tsx` default → `route:` HANDLES; `[id]` → `:id`; Pages API default → GET; do not duplicate React |
| RabbitMQ | amqplib literal/`Type.member` → exchange/queue/binding; BINDS; publish/consume |
| Kafka | literal send/subscribe; Nest `*kafka*.emit('…')` PUBLISHES; `@EventPattern('…')` CONSUMES; unique `Type.member` in the index; ident / env prefix / ambiguous skip |
| MCP multi-graph | several `--config`; no id merging; `root` on matches; `stats.graphs` |
| OQ-23 Nest path | ✅ #2–#4 + follow-up: unique enum/object `ApiPath.x` in the index; without tsc |
| OQ-24 http-client | ✅ #5+#7 orval `{url,method}`; hop component→route; `gql` tagged / `useQuery`; v0.6 #8 unique `*Document` |
| Live Nest+React dogfood | Lola-front 2026-08-30: component→route **50**, CALLS→route **225**; Twenty + `twenty-shared`: route **12** (no `POST /`), gql 16 |
| OQ-25 find substring | ✅ v0.3.2 #8 without code: exact name / `%#Name` / `%.name` / `%::name`; `SignIn` ≠ `SignInUp` by design |
| find MCP | `%::name` / `%#name` / `%.name` (id and name); limit 50; no LIKE ESCAPE; description is not "Rust only" |
| env module/class | `process.env` outside an fn → `mod:`/`file:` seed; class method → `fn:file#Class.method`; constructor/field — not a module |
| N-10 drop | simple-name CALLS skip an `fn` from `impl`; the node remains; free `fn drop` without regression |
| Rust impl fn id | `fn:crate::mod::Type.method`; kind `fn`; no trait in the id; `find drop` → `%.drop` |
| Rust method CALLS | unique `.m` / `Type::method` on `impl_fn_ids`; ambiguous → no edge; 0.85 |
| TS method CALLS | unique `obj.foo()` / `obj?.foo()` / `User.save()` to `fn:file#Class.method`; free `#foo` is not in unique `.foo`; ambiguous → no edge; 0.85 |
| TS path aliases | nearest `tsconfig.json` `paths`+`baseUrl`; JSONC; relative `extends`; id = the real file |
| TS bare IMPORTS | `pkg:name` (`pg`, `@nestjs/common`, subpath → package); no node_modules/version; `@/` is not a package; 0.90 |
| MCP index in the plan | After graph changes: a separate item in the plan `ctxspan index .` + reload MCP + `find`/`stats`; do not close with "graph is outdated" |
| OSS NestJS #20 | [boyd999/starter-react-nest](https://github.com/boyd999/starter-react-nest): `route` 1 + `component` 1; clone outside git; `.ctxspan/` not in graph-ai |
| MCP UX #22 | `stats` `indexed_at`+`index_age_seconds`; callers/callees `confidence` (CALLS); find `fn_role` method/free; JSON additive |
| OQ-23 Nest path | see above: v0.3.2 #2–#4 |

Decisions v0.1 — see the previous STATUS entries / [V0.1.md](V0.1.md).

---

## Last session

**Date:** 2026-12-06 (v0.10.3 route-extraction quality; before it P-38/ADR-035 and P-37/ADR-034 the same day; visualize rounds implemented 2026-12-05)

**v0.10.3 — route extraction quality.** The owner reported missing HTTP routes (pipeline-manager) and a list that looked incomplete (dmp-backend). The `gql` graph was already correct (404 = 125 + 274 + 5), but «Путь» showed a 24-row balanced sample, and three extractor defects silently deleted real endpoints: (1) NestJS cleared the pending decorator stack on a `comment` child, so `@Post(...)` … `// @TODO` … `@ApiOkResponse()` … `method()` looked undecorated — pipeline-manager went 11/14 → **14/14**; (2) Express `continue`d when the handler fn was not resolved, deleting factory handlers and unknown controller methods — the route node is now always emitted (`no_handler` is the honest hole); (3) `router.all` was not an HTTP method; (4) a named-import handler fell back to a global name lookup, so two `downloadLog` exports killed `GET /pipeline/jobs/:id/ddm-session-logs`; (5) the TS extractor skipped object shorthand methods (`module.exports = { async getConfig() {} }`, `export const c = { async getSettings() {} }`, the first `async` member even inside a tree-sitter `ERROR` node), so controller routes had no `fn` to point at. dmp-backend routes **48 → 56** (55 with `HANDLES`, one factory handler honestly `no_handler`), `fn` 3720 → 4115; the page now lists **all 460** ids grouped by type with counts, nested rows indented and the list scrollable, filter returns every match. `cargo test --workspace --no-fail-fast` **963 passed / 105 suites / 0 failed** (+7 tests), fmt clean. No commit, no version bump; live repos still need `ctxspan index .` + a `visualize` restart + MCP reload.


P-37 / [ADR-034](KNOWLEDGE_BASE.md#adr-034-graphql-gql-nodes-are-root-operations-nested-resolvers-are-attached-not-promoted-p-37) — GraphQL `gql` nodes are now the **root operation field** (`gql:Query.order`, `gql:Mutation.account`, `gql:Subscription.job`), and the nested `extensions` resolvers attach to that root with `RESOLVES` instead of becoming fake roots. The extractor gained three passes (per-file facts: imports, enum/const tables, type names, default-export kind, re-exports, barrels; module shapes; emission), namespace naming `scope` (queryMixin only) → `customTypeName` → inline `new *ObjectType({name})` → guarded inline factory → identifier → `type_names` → import/default-export/barrel → T6′ (a factory names the root only when its first parameter provably flows into a GraphQL object-type `name:`), computed enum keys for subscriptions, `subscribe` as a resolver target (0.70 for a named filter), and the client-side alias fix `result: project { … }` → `gql:Query.project`. `parse_mixin_extensions` is deleted; the v0.9.4 alias form `activityLog: queries.activityLog` keeps its `RESOLVES`. Docs: [EXTRACTORS.md](EXTRACTORS.md) (root contract, T6′ blind spot, `no_data` subscriptions, false-negative policy — the core verbatim limitations are preserved), [NODE_IDS.md](NODE_IDS.md) (no 3-segment ids, several `RESOLVES` allowed, alias is not identity), [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md) (two new fixtures/goldens). dmp-backend (fresh copy, `resolvers.map.json` oracle): **125 roots = Query 61 / Mutation 52 / Subscription 12**, phantom 106 → 0, missing 91 → 0; frontend match **30 → 104/107** on the old reference set and **114/115** freshly extracted (only `gql:Query.const`); subscriptions 10/10; data paths kept for all 34 shared roots and no client-facing operation regressed (old 76/140 → 23/125; the rest are 70 external, 14 CRUD-only → P-38, 12 event subscriptions, 4 deep, 2 static catalog). `cargo test --workspace --no-fail-fast` **919 passed / 104 suites / 0 failed**, fmt clean, no existing golden changed, jobs 1 vs 4 identical. The independent tester reproduced every number; D-1 (a lost verbatim limitation string) and D-2 (doc precedence vs code) were fixed, including a `scope`-only-on-`queryMixin` guard and its regression test, and the verdict is **PASS**. No commit, no version bump.

Owner check after acceptance found two remaining defects, both fixed in the same working tree: (1) the incremental index trusted per-file hashes only, so an upgraded binary re-ran `ctxspan index` on the live `dmp-backend` and silently kept the old graph — `crates/ctxspan-core/build.rs` now hashes every `crates/ctxspan*/src` file into `CTXSPAN_EXTRACTOR_FP`, the indexer stores it in `graph.db` and rebuilds from scratch on a mismatch (with a `note: extractor code changed` line); (2) the `Путь` discovery list was one 20-id page sorted by id, so 125 operations showed only `Mutation.*` and `Query` looked missing — the page now loads up to 500 ids, shows a balanced sample (6 routes / 6 Query / 6 Mutation / 6 Subscription), filters as you type and reports `показано N из M`. Verified in the browser and on the live repo: `dmp-backend` re-indexed to **125 = 61/52/12** (phantom 0, missing 0), `cargo test --workspace` **921 passed / 104 suites / 0 failed**.

Owner follow-up after the acceptance: the «Диагностика» disclosure is now **open by default** (`<details … open>`). `selectTab()` opens it for a diagnostic tab but no longer closes it on «Обзор»/«Изменения», and the `toggle` guard that refused to collapse while a diagnostic tab was active was removed — the summary now always works, the active panel stays visible and the summary keeps `Диагностика: <name>`. A `:not([open])` rule hides the tab row, because the author `display: flex` had been overriding the browser's own `<details>` hiding, so a «collapsed» panel still showed its buttons. Onboarding «Где дыры» and `#tab=holes|modules|…` still open it; the collapsed state is not persisted. `visualize_p2_page_markers` covers the markup, both removed code paths and the CSS rule. Page 306 581 bytes (340 796 with `--files crates/ctxspan-core/src/impact.rs`), CSS 30 149; `cargo test --workspace --no-fail-fast` 103 suites / 877 passed / 0 failed, `visualize` 27/27. Browser check on the default, `--files` and workspace servers: open on first load, open across the overview tabs, collapse hides the row and reopen restores it, diag tab and deep links reopen it, console 0 errors. No commit, no version bump.

UI/UX round 1 (six browser defects, all client-side): (1) `TAB_OWNS.node` now owns `row`/`path`, so `runRoute`/path canvases are not wiped by `fillCard → selectTab("node")` and the start card stays hidden; (2) workspace duplicate ids are repo-scoped — match/suggestion/hole/hub clicks pass `root`, `dedupeMatches` keys by `(root, id)`, the card shows `репо:` and explain/callers/blast/load-more take the root from `catalog`; (3) `closeSuggest()` invalidates the token and debounce timer, and blur closes through it, so a late `/api/find` cannot re-open the dropdown; (4) the input stops Esc propagation while the suggestion list is open, so the first Esc only closes it and the second clears the selection; (5) the stale banner is Russian with the raw reason in «Подробности», workspace `missing/stale/invalid` map to Russian with raw `reason` in `title`, and impact source reads `файлы` with the raw token in `title`; (6) `paintHeaderStats()` follows the active repo chip (`весь workspace` for the aggregate). Page 291 412 bytes (325 627 with `--files`), CSS 30 021, TTFT 160 / 162 ms. Tests 27, `cargo test --workspace` 103 suites / 877 passed. No commit, no version bump. Browser acceptance of the six scenarios remains with the tester.

UI/UX round 2 (11 browser defects, all client-side): the boundary canvas is owned by the node tab (`TAB_OWNS.node` + `boundary`); `applyNavState` rebuilds `openModule`/`drawCycle`/`runRoute`/`runBoundary`/`loadNeighbors` from the history state and carries `root`; workspace all-repos route/boundary get candidate roots + an `ambiguous` chooser, path is repo-scoped, discovery dedupes `(root, id)`, saved view/hash keep `root`, and the start card is hidden behind matches; impact overlay/target keep `root` and `loadNeighbors` falls back to `nodeRoot(id)`; all-repos modules/hubs say «Выберите репозиторий…» and the per-repo caches reset on a chip switch; `matched_by`/severity are Russian and ambiguous files are no longer «не найдено»; field suggestions close on a token/timer-invalidating `close()` with a local Esc and click/Enter/Space selection; `ageLongRu` carries 60 minutes; Esc closes `#shortcuts` first; blast 0 targets gets a blast hint, the callers note no longer duplicates `omitted_by_limit`, hole chips expose `aria-pressed`; `drawCycle` refreshes the card, crumbs and live region. Page 302 144 bytes (336 359 with `--files`), CSS 30 094, TTFT 137 / 159 ms. `cargo test --workspace` 103 suites / 877 passed. No commit, no version bump. Browser acceptance of the 11 scenarios remains with the tester.

UI/UX round 3 (six remaining defects, all client-side): the `popstate` restore is awaited and guarded by `historyRestoring`/`historyRestoreToken`, so `pushHistory`/`updateHash` cannot truncate the forward stack; a repo-chip switch keeps the active tab (`keepTab`) and re-scopes the selected node to the chip (`rootOverride = repoFilter`, with `repoFilter` now ahead of `nodeRoot` in `loadNeighbors`); the empty-canvas hint follows blast/impact mode; hole chips are resynced from `#holes-kind` after a click; the remaining impact tokens read `важность` (filter summary, legend, help, sort, overlay, handoff); all-repos discovery queries every `workspace.repos[].root`, so boundary suggestions include both repos. Page 304 802 bytes (339 017 with `--files`), CSS 30 094, TTFT 124 / 133 ms. `cargo test --workspace` 103 suites / 877 passed. No commit, no version bump. Browser acceptance of the six round-3 scenarios remains with the tester.

UI/UX round 4 (two remaining defects, all client-side): a reload/deep link with `#sel=mod:…&tab=modules` now rebuilds the module picture — `applyHashState` is `async`, takes the modules branch (`selectTab("modules", true)`, `await openModule(hash.sel)`, `hashTabDone`), and boot awaits it before clearing `initInProgress`; `openModule` announces the node count after drawing. Back into a node that was merely a neighbour on another root's canvas now redraws it: `canvasAnchor` stores the id the picture was drawn for (`drawGraph`/overlay root, cleared with the canvas) and the fast `focusNode` path requires `canvasAnchor === state.sel` when `tab === "node"`; module/path/cycle/overlay canvases keep the fast path. Page 306 646 bytes (340 861 with `--files`), CSS 30 094, TTFT 116 / 152 ms. `cargo test --workspace` 103 suites / 877 passed. No commit, no version bump. Browser acceptance of the two round-4 scenarios remains with the tester.

UI/UX round 4b (one medium regression, client-side): a click on a node inside an already drawn module or cycle graph kept wiping the canvas because `TAB_OWNS.node` did not own `module-focus`/`modules`/`cycle`; the node tab now owns them too, so the click keeps the picture and shows the node card, while `modules`/`cycles` keep their own ownership and switching to «Изменения»/«Путь»/«Граница»/«Дыры» still clears. The `TAB_OWNS.node` test markers were updated. Page 306 907 bytes (341 122 with `--files`), CSS 30 094, TTFT 126 / 164 ms. `cargo test --workspace` 103 suites / 877 passed. No commit, no version bump. Browser acceptance of the module/cycle-click scenario remains with the tester.

**Final browser acceptance (visualize UI/UX rounds 1–4b).** The tester re-ran every round on the final build (default `39355`, `--files crates/ctxspan-core/src/impact.rs` `41173`, workspace `/tmp/opencode/ws-p2.yaml` `40441`) and found **no remaining defects** (26 fixed: 6 + 11 + 6 + 2 + 1). Verified in the browser: module 19/78 → click a node → 19/78 + card, overview 50/120 → click → 50/120, cycle 20/36 → click `C` → 20/36, switching tabs still clears, module → node → Back → Forward keeps 19/78; reload and `#sel=mod:…&tab=modules` → 19/78 with a matching live region; `MultiGraph.len` 50/82 → `MultiGraph.impact` 9/13 → Back → 50/82 → Forward → 9/13; the round-3 set (Back/Forward chain, chip keeps the tab, blast hint, hole chips, «важность», both-repo boundaries) and the user repro (`GET /api/deep` 4/3, no start card) are green; all 17 route/gql items, workspace cross-repo topic, search, callers, impact filters/sort/progress/seeds, exports, theme, onboarding/demo, deep links and the 3-server console/network log are clean. Page 306 907 bytes (341 122 with a change set), CSS 30 094; `cargo test --workspace --no-fail-fast` 103 suites / 877 passed / 0 failed, `visualize` 27/27. No commit, no version bump.

**Final browser acceptance (P2 accepted).** All `V-21…V-30` checked in the in-app browser at 1000×700 and 1936 px, single-repo, `--files crates/ctxspan-core/src/impact.rs` and `visualize --workspace` (two repos). Verified: fresh load has **0 failed requests** and empty status (cycles/hubs/coverage/meta load in parallel); cycles `6 / 51 / 44`, hubs grouped, load-more `82→164` edges and omitted `154→104`; callers `Показать ещё 50` `49→99`, omitted `182→162`; blast without a node is empty (0 rows, no impact source), blast from `MultiGraph.len` shows `49` targets with severity/confidence/checkboxes/progress; `#speed` TTFT **437 ms** on `--files`; semantic zoom shows node names at 25% and hides edge labels; theme light/dark/system repaints without reload and persists; header `main · 4122070`, index age and `не git-репозиторий` for the no-git workspace copy; deep link `#sel=…answer_json&tab=node` wins over the saved `MultiGraph.len` (hash and card stay on `answer_json`), `--files` reload keeps `sort=distance` and `low` off; onboarding hides on the first search selection and stays hidden after reload; hand-off shows «Вопрос для агента скопирован.», the prompt contains the exact id and `path:line`; legend, demo (`3` targets: critical 2 / low 1), repo chips `ctxspan`/`ctxspan-copy` with `9 226` aggregate nodes and the honest `кросс-репо связей: 23 · артефакт missing`; skip link receives the first Tab with a visible 2px focus ring, `/`, `?` and arrow-key tabs work; page `285 993 B` (`320 208 B` with a change set), CSS `29 917 B`, no external fetches. Nine defects found in two browser passes were fixed and re-checked. `cargo test --workspace`: 103 suites, **877 passed, 0 failed**.

Second browser acceptance pass: two remaining defects fixed. (A) A deep link to a node outside the current canvas (`#sel=…&tab=node`) now wins over the saved view: `applyHashState` calls `loadNeighbors(hash.sel, 1)` when the node is not on the canvas (the saved-view request uses the same key and is aborted), then re-applies `hash.tab` only if the selection is still the deep-linked node; `initInProgress` keeps `updateHash`/`pushHistory` blocked until then. (B) `dismissOnboarding()` moved into `fillCard(id)` for `id != null`, covering search/autocomplete, `loadNeighbors`, saved-view restore and impact targets, so the per-repo key `ctxspan.onboarding.v1:<repo>` is written on the first node open and a reload stays hidden; `fillCard(null)` still does not dismiss. Page 285 993 bytes (320 208 with `--files`), TTFT 126 / 139 ms. `crates/ctxspan/tests/visualize.rs` asserts both markers, still 27 tests; `cargo test --workspace` 103 suites / 877 passed. No commit, no version bump. Final hash/selected values and the localStorage key remain browser checks.

Visualize P2 browser acceptance fixes (7 defects, client-only): (1) request tasks are now per key (`activeTasks` `Map`), so boot `cycles`/`hubs`/`coverage`/`meta` no longer abort each other and `Запрос отменён.` appears only for a user cancel or a same-key replacement; `Отменить` still cancels everything. (2) The incoming hash wins over the saved view: `boot()` snapshots it and blocks `updateHash`/`pushHistory` during init, then applies `sel/tab/fsev/fdir/sort/fkind/ffile` from the snapshot. (3) Blast without a node clears the table/counters and hides the impact change-source/files block. (4) Callers paint `Показать ещё 50 вызывающих` from the initial loader too, not only from load-more. (5) The initial `--files` impact calls `maybeTimeToFirstTarget()`. (6) Semantic zoom hides edge labels below 0.55 but node names only below 0.2 (rendered text ≥ 10 px down to 0.12). (7) Onboarding is dismissed on node selection, demo and any example button, not only `Понятно`. Page 285 609 bytes (319 824 with `--files crates/ctxspan-core/src/impact.rs`; was 282 812 / 317 027), CSS 29 917; measured TTFT 127 / 140 ms. `crates/ctxspan/tests/visualize.rs` 27 tests with the new guards, `cargo test --workspace` 103 suites / 877 passed / 0 failed. No commit, no version bump. Browser-only acceptance (network log with 0 aborted boot requests, hash/sort/low values, 25% zoom, clipboard) is still the reviewer step; this environment has no browser.

**P2 implementation (before the browser fixes).** Visualize P2 product UX (V-21…V-30): the page now continues past the 50-node cap (load-more for neighbours/targets/callers, `#walk-limit` up to 500), has a keyboard/ARIA path (skip link, focus rings, tab arrows, `/`/`f`/`?`, live region, `aria-current`), semantic zoom and a persistent light/dark/system theme with 6/6 contrast pairs ≥ 4.5:1 in both themes, honest repository identity (`branch · short HEAD`, index age, stale reason, `не git-репозиторий`), per-repo view persistence with `#reset-view`, one affected surface (`Изменения`/`Кого заденет` over the same table), an agent hand-off prompt with collapsed MCP/CLI instructions, a real workspace view (`visualize --workspace`, repo chips, additive `root` filter, dashed cross links or an honest note), progress/cancel with `AbortController` plus a `#speed` panel, and first-run onboarding/legend/demo. Additive server: `limit` on `neighbors`/`blast`/`coverage`, `root` on 18 endpoints, `/api/meta` git identity and `workspace` object. Measured on this repo before the browser fixes (4 613 nodes / 9 963 edges): page 282 812 bytes (317 027 with a change set), CSS 29 917, server-side TTFT 159 ms; synthetic 22 950-node graph: TTFT 444 ms. `crates/ctxspan/tests/visualize.rs` 22 → 27, `cargo test --workspace` 103 suites / 877 passed / 0 failed. No commit, no version bump. A headless browser is still unavailable: browser render/layout ms, the 50%-zoom visual check and copy actions remain the reviewer step; `#speed` instruments them for that pass.

Product-review session on the real repositories `dmp-frontend` (5118 tracked, CRA + Apollo Client + codegen) and `dmp-backend` (2093 tracked, Express + Apollo + Mongoose). First — checking v0.10.0 as a product (verdict "needs work", [PRODUCT_REVIEW_2026-12-05.md](PRODUCT_REVIEW_2026-12-05.md)), then implementing the entire list **P-18…P-36** and re-measuring on the same repositories.

Highlights after the fixes (release, before → after): backend `route_to_data` gql **20/140 → 84/140** (+48 `external`, 8 `no_data`); routes with data **10/47 → 39/48** (+2 `external`, 2 `no_data`, 5 `test_fixture`); collection holes **21 → 14** (raw 16, 2 test ones hidden); `impact userMiddleware.js` **0 → 32** (31 route); frontend gql without incoming CALLS **99/107 → 1/107**; `coverage` holes **106 → 0** (`client_operations: 106`); `route:UI` **0 → 16**; false Next.js routes **3 → 0**; `impact const.ts` **0 → 50**; workspace **1 → 31** links (30 gql), cross-repo impact yields 10 backend resolvers; `span` on a Russian-language question **2 → 36 nodes**.

Second pass over minor items: `unlinked_kind` now distinguishes `external` (external service/CH/blockchain/outbox) and `test_fixture` (a route from a spec); barrel re-exports (`export {x} from`, `export * from`) and `this.<field> = createX(...)` produce CALLS; gql operations with a shared root field got `gql_op:<Name>` + `ALIASES` (frontend 266). Routes with data 30→39, gql `no_data` 56→8.

Result: `cargo test --workspace` green (0 failed), golden `v0.10-impact.json` updated deliberately (mod-seed). Release indexing: backend 8249 nodes / 22981 edges, frontend 11309 nodes / 27661 edges. The code was not committed and the version was not bumped — the changes are in the working tree for v0.10.1.

Separately (docs-only): the README was rewritten as a product one (250 lines: a hero with a verified `impact` output, a short install, `impact` in 60 seconds, MCP/CLI tables, honest limitations); the `impact` manual was moved to [IMPACT.md](IMPACT.md), the full command reference — to [CLI.md](CLI.md). The code, the version and the graph did not change.

Then every Russian Markdown page was translated to English: `AGENTS.md` and 31 pages under `docs/`, including the historical `V0.1`–`V0.8`. Code fences, commands, paths, ids, numbers and metrics were kept; anchors were remapped centrally and all internal links checked. The README gained a short **Why it exists** block (problem → solution) and a link to [BACKGROUND.md](BACKGROUND.md). The only Cyrillic left is quoted data: a Russian `span` query in the product review and an SQL comment in a status row.

Visualize P0 product UX: the page now opens with a review entry point instead of eight equal tabs — repo/index header, ranked targets first, focused chain on click (40–150%), collapsed unlinked/advisory, seeds off by default, module list and grouped search; `/api/meta` gained `root`. Measured on this repo: 23 nodes on the default impact canvas instead of 128, 18 targets for `impact.rs` (11 medium / 7 low), page 143–177 KiB. Not committed; version not bumped.

Visualize P0 follow-up (4 defects from browser review): module click now uses the fitted `module-focus` layout (`breadthfirst` + `fitElements` 0.4–1.5) instead of zoom 100% "fur" (`ctxspan-core` 1-hop IMPORTS = 24 nodes / 100 edges, omitted 0); the node-card blast caption is Russian (`узлов в охвате: N`) with the raw English `summary`/`advisory` in collapsed «Оговорка инструмента»; the changed-file row reads `N узлов в файле` (distinct from `summary.changed_nodes`); the `включить тесты` checkbox is an inline row (`.mini-form label.kind`). `cargo test -p ctxspan --test visualize` 17/17. Not committed.

The docs-translation regression is closed too: `EXTRACTOR_DOCS` in `crates/ctxspan-core/src/explain.rs` still carried Russian limitation lines while `docs/EXTRACTORS.md` is English, so `limitations_are_verbatim_in_extractors_doc` failed. The constants were regenerated verbatim from the English doc (`Limitations` / `Does not see` / `Does not index` paragraphs), and the full workspace suite is green (`cargo test --workspace --no-fail-fast`: 103 suites, 0 failed).

Visualize P1 product UX (V-08…V-20): the review workflow is complete — grouped/filterable target table with per-file heads, review checkboxes with `localStorage` progress, change-source context, search autocomplete with recent queries, boundary/route discovery lists instead of exact ids, hub search and grouping, non-recursive cycles with min length and shared-edge ranking, holes counters/filters with the test policy, copy/`Почему?`/blind spots on the node card, textual path and caller chains, copy-link/PNG/SVG/Markdown export with print CSS, breadcrumbs and browser Back/Esc. Additive endpoints: `/api/explain` (core explain payload), `/api/callers-tree` (same shape as `/api/callers`, depth 3; `/api/callers` keeps 1–2), `/api/kinds` (discovery ids for `pkg:`/`crate:`/`mod:` and `route:`/`gql:`); `cycles?limit`, `coverage?include_tests`, init `source`. Measured on this repo: page 232 493 bytes (266 917 with `--files crates/ctxspan-core/src/impact.rs`), CSS 24 324 bytes, 18 targets with confidence on all (min 0.85), explain 8 outgoing edges + 13 verbatim limitation lines, callers depth 3 = 46 nodes/56 edges (`partial`), 119 cycles of which 113 self-recursive hidden by default, 7 holes (5 `READS|WRITES`, 2 `RESOLVES`). `crates/ctxspan/tests/visualize.rs` 17 → 22, `cargo test --workspace` 103 suites / 0 failed. No commit, no version bump. Browser acceptance at 1000×700 and ≥1400 px is the next reviewer step (no browser in this environment); the page passed static checks (ES parse, DOM id cross-check, balanced tags, no duplicate helpers).

Browser review found four P1 defects; they are fixed pointwise: V-09 (the 4-column `@media (min-width: 1400px)` target row removed, compact two-line rows at any width, sidebar `clamp(360px, 32vw, 560px)`), V-16 (`holeIsTest` accepts whitespace before `fixtures/...`, counters/`показано N из M` follow visible rows, Russian empty state when all 7 repository holes are hidden), V-19 (`.export-menu` right-aligned with `max-width: calc(100vw - 16px)`, closes on outside click/tab switch/item), V-13 (`Путь` prefills empty `#graph-path-from`/`#path-from` from the selected node without overwriting typed values). The inline JS parses, `/api/coverage` returns 7 `fixtures/` holes and the new client regex hides 7/7; the browser re-check of `scrollWidth`, field values and row line count remains a human step.

### Dogfooding ctxspan

**Stale graph after upgrade + `Путь` discovery (2026-12-06)**

| Field | Value |
|------|------|
| **Used** | `ctxspan index` on a copy of the live `dmp-backend` graph and then on the live repo, `visualize` + `/api/kinds`, `stats`; the graph page itself for the tab check |
| **Stage** | owner-reported acceptance regression · diagnosis on a preserved old `graph.db` · fix · browser re-check |
| **Index** | old graph 8249 nodes / 22981 edges (140 `gql`); after the fix 8358 / 23134 (125 roots); note printed once, then a no-op run skips 1684 files |
| **Tools** | `index` (incremental → auto full rebuild on fingerprint mismatch), `visualize --no-open` + `/api/kinds?kinds=gql&limit=500` (125 ids, 61 Query), browser: 24 balanced rows, filter `Query.account` → 1 row, 0 console errors |
| **Assessment** | the product now fails loudly/safely on an extractor upgrade instead of silently serving a stale graph, and the operation list no longer hides a whole operation type behind a page cap |
| **Improve** | the fingerprint invalidates the whole graph even when only one extractor changed (no per-extractor invalidation yet); the list counter is text-only, there is no “показать все” in the tab; the graph page cannot say “this graph was built by another binary version” before a re-index runs |
| **Recommendations** | per-extractor fingerprints (rebuild only the affected nodes) as a P-13 follow-up; expose `extractor_fingerprint`/`built_by` in `stats` and the header; a `visualize --check` smoke test that asserts `Query`/`Mutation`/`Subscription` are present in `/api/kinds` |

**P-37 GraphQL root operations (2026-12-06)**

| Field | Value |
|------|------|
| **Used** | `ctxspan index` on fresh copies of dmp-backend and dmp-frontend, `find`, `coverage`, `route-to-data` on all 125 roots, `explain` on `gql:Query.account`/`gql:Query.order`/`gql:Subscription.job`, `stats`, workspace client↔backend matching via SQL on both `graph.db`; the graph page was not needed (extractor work) |
| **Stage** | correctness fix of the API layer · three independent passes (architect design, developer, independent tester) · live-repo census old vs new |
| **Index** | backend 1684 files → 8358 nodes / 23134 edges, 47 s cold / 156 ms incremental; frontend 60 MB copy → 115 `gql` ids; workspace match 114/115 fresh and 104/107 on the reference set |
| **Tools** | `gql` 140 → 125 (61/52/12), phantom 106 → 0, missing 91 → 0; subscriptions 12/12 `RESOLVES` 0.70; `gql_without_resolves` 0; data ≤3 hops 23/125 with 0 client-facing losses; `impact`/`route_to_data` on a root still reach the table/collection through `RESOLVES` |
| **Assessment** | the root-operation contract is what the client codegen actually calls, and the three-pass extractor is honest: it emits nothing when a namespace name cannot be proven. This is the first slice where cross-repo match rate became a measured number rather than an anecdote |
| **Improve** | 102 of 125 roots have no static data path ≤3 hops — most are genuinely external, but 14 CRUD-only namespaces stay silent because the generated `get`/`list` resolvers are shared; `find updateGlobalOrgInfo` now finds the `fn`, not a `gql` node, which is correct but needs a doc hint; the graph has no way to express “generated, service-bound” fields yet (P-38) |
| **Recommendations** | ship P-38 only when a user hits `no_data` on a CRUD namespace; add a `gql`-specific dogfooding KPI (client↔backend match, subscriptions with `RESOLVES`, roots with data) to the release checklist; make the tester rerun the oracle census automatically from `resolvers.map.json`; a `--fail-on` style gate for “phantom gql roots > 0” would have caught the old model in CI |

**P-38 / ADR-035 field-level `gql` (2026-12-06)**

| Field | Value |
|------|------|
| **Used** | `index` on fresh copies of dmp-backend/dmp-frontend, `coverage`, `route-to-data` (`gql:Query.job.list`, `gql:Query.order.list`, `gql:Query.unknown.list`), `impact --files src/schema/queries/job.js`, `explain gql:Query.job.list`, `workspace link --json`, `visualize --no-open` + `/api/kinds?kinds=gql&limit=2000`, `find`/`stats`; oracle census from `resolvers.map.json` and a raw node/edge dump for jobs 1≡4 |
| **Stage** | P-38 implementation (extractor + surgical core) · oracle verification · FE↔BE re-measurement |
| **Index** | backend 1684 files → 8637 nodes / 23966 edges (47 s cold); frontend 3647 files → 11321 nodes / 27665 edges (73 s cold) |
| **Tools** | `gql` 404 = 125 + 274 + 5, leaves 325 == oracle (missing 0 / phantom 0), roots 61/52/12; P-38 64/113 data edges; `route_to_data` job.list ok + collection:Job; coverage 0 gql holes; `/api/kinds` 404; workspace gql links 114, subscriptions 10/10, client_operations 114 |
| **Assessment** | the root is still the client contract, and the edge chain root → leaf → collection now answers «what data does `Query.job.list` touch» without inventing nodes; the strict model proof keeps the false-positive rate at zero on the oracle |
| **Improve** | (this task) no per-rule telemetry in `stats`/coverage — the 10 service vs 54 factory split needed a one-off script; a `span` word anchor drops *all* nested `gql` candidates even when the user genuinely asks about a leaf by a partial name; an imported `...object` spread is a silent false negative; P-38 rules 2/5 have no live examples, so they are unit-only; the coverage `collection_without_reads_writes` still reports 12 collections on dmp — some may be genuine external writes, but there is no per-collection explanation |
| **Recommendations** | a `stats`/`coverage` breakdown of data-edge proof forms (`service-literal`/`model-name`/`factory-name`/`factory-literal`) so regressions in one rule are visible; `route_to_data --unlinked-only` over a namespace to list all `no_data` leaves with the missing proof; a `gql` selection-path model only when client extraction stores paths (ADR-035 revisit trigger); make the oracle census a test fixture script so every GraphQL change re-measures 404/325/125 automatically |

**Route extraction quality + complete «Путь» list (2026-12-06, v0.10.3)**

| Field | Value |
|------|------|
| **Used** | `index` on fresh copies of dmp-backend and pipeline-manager, `coverage`, `find`, `route-to-data`, `visualize --no-open` + `/api/kinds`, the browser page itself (grouped list, filter, canvas) |
| **Stage** | owner-reported quality regression («нет всех http ручек») · ground truth from the source decorators/registrations · three extractor defects + one UX defect fixed |
| **Index** | dmp-backend 1684 files → 9022 nodes / 24810 edges (50 s cold), routes 48 → **56**, `gql` still 404; pipeline-manager 503 files → 2735 nodes / 7928 edges, routes 11 → **14/14** |
| **Tools** | NestJS `@Controller` ground truth 3 controllers / 14 decorators = 14 routes; Express ground truth 53 `router.*`/`app.*` calls = 56 route nodes (mounts/duplicates explain the difference), 55 with `HANDLES` and one honest `no_handler` (factory handler); «Путь» **460 rows** (56 + 404), headers `Маршруты — 56` / `Query — 195` / `Mutation — 197` / `Subscription — 12`, filter `Query.job` → 6, 0 console errors, page 211-px list viewport scrolled |
| **Assessment** | an endpoint is a contract: hiding a route because its handler could not be resolved turned a `no_handler` hole into silence — exactly what the owner experienced as “missing routes”. The list now shows everything, so a missing operation is a graph fact, not a page cap |
| **Improve** | no self-check metric tells the user “the extractor saw 53 registrations and emitted 56 routes” — the discrepancy is only visible by hand; the «Прочее» group is unused on these repos; a route without a handler is visible only through `coverage`, not in the page; the browser check is manual (page-marker test asserts source strings) |
| **Recommendations** | per-extractor `stats` counters (calls seen / nodes emitted / skipped reason) so a regression like “14 decorators → 11 routes” is visible without a fixture; a `ctxspan extractors --check <repo>` self-test; a browser assertion harness for the «Путь» list (row count == `/api/kinds` sum, filter exact) instead of source markers; keep one fixture per framework where the route count is asserted exactly |

**Visualize «Диагностика» default-open (2026-12-06)**

| Field | Value |
|------|------|
| **Used** | `ctxspan visualize --no-open` (default, `--files crates/ctxspan/assets/visualize.html`, `--workspace /tmp/opencode/ws-p2.yaml`); `/api/meta`, `/api/find`, `/api/cycles`, `/api/hubs` behind the panels |
| **Stage** | one-line UI preference after the accepted rounds 1–4b · browser re-check · size/tests |
| **Index** | repo graph 4 613 nodes / 9 956 edges, fresh (`main`, HEAD `78e16e3`); page 306 581 bytes (340 796 with a change set), CSS 30 149; 3 servers, 0 console errors |
| **Tools** | `diag-tabs` open state read through the DOM; the four flows (first load, overview switch, manual collapse, diag tab/deep link) checked on three servers |
| **Assessment** | the disclosure is open where the user expects it and the summary is no longer a dead control while a diagnostic tab is active |
| **Improve** | the panel state is not part of the saved view/hash, so a reload always opens it — fine for this request, but links cannot express «collapsed» |
| **Recommendations** | persist the collapsed state in `localStorage` only if users ask for it; a page-marker assertion for the disclosure is enough, a browser smoke command would still be better for CI |

**Visualize UI/UX final acceptance (2026-12-06)**

| Field | Value |
|------|------|
| **Used** | `ctxspan index .`, `ctxspan visualize --no-open`, `--files crates/ctxspan-core/src/impact.rs`, `--workspace /tmp/opencode/ws-p2.yaml`; every page panel against the live endpoints (`/api/find`, `/api/neighbors`, `/api/route`, `/api/boundaries`, `/api/path`, `/api/impact`, `/api/blast`, `/api/callers`, `/api/cycles`, `/api/hubs`, `/api/coverage`, `/api/kinds`, `/api/open`) |
| **Stage** | visual acceptance of rounds 1–4b · single-repo + change-set + two-repo workspace · console/network/size |
| **Index** | repo graph 4 613 nodes / 9 956 edges, fresh (`main`, HEAD `4122070`); workspace 9 226 nodes / 19 919 edges (links 23); page 306 907 bytes (341 122 with a change set), CSS 30 094; 3 servers, 0 console errors |
| **Tools** | `impact.rs` 110 changed / 18 targets; `GET /api/deep` 4 nodes / 3 edges; module 19/78; cycle 20/36; boundary `pkg:@acme/worker` 2/1; workspace topic 7 nodes / 1 `CROSS`; callers 100 rows + 315 omitted; module reload/deep link 19/78; Back 50/82 → Forward 9/13 |
| **Assessment** | the UI/UX vertical slice is accepted: the reported repro, both history directions, reload/deep links, workspace duplicate ids and the module/cycle click all keep the picture and a matching card/live region; no dead control or false «not found» remained in the sweep |
| **Improve** | the impact checklist survives reload only through the server-side `--files`, not through the hash; a cycle hash carries no cycle index, so reload legitimately shows the hint; `#speed` TTFT measures a long-lived tab, not a cold open |
| **Recommendations** | persist the last impact inputs in the saved view (with a clear «re-run» action); add the cycle index/seed to `navState` if a shared cycle link is wanted; a `visualize --check` smoke command for CI (endpoints + page markers) since headless browser runs are still manual |

**Visualize P2 (2026-12-05)**

| Field | Value |
|------|------|
| **Used** | `ctxspan index .`, `ctxspan visualize --no-open`, `/api/meta`, `/api/impact`, `/api/explain`, `/api/neighbors?limit`, `/api/blast?limit`, `/api/coverage?limit`, `/api/callers-tree?limit`, `/api/find?root`; `visualize --workspace` in the new workspace test |
| **Stage** | Visualize P2 implementation · server measurements on the repository graph · synthetic large graph · workspace test run |
| **Index** | repo graph 4 613 nodes / 9 963 edges, fresh (`main`, HEAD `4122070`); synthetic 22 950 / 49 205; page 282 812 / 317 027 bytes, CSS 29 917; TTFT 159 ms / 444 ms |
| **Tools** | `impact` demo file 3 targets (`critical 2 / low 1`), `/api/coverage` 7 holes, `/api/explain` + `/api/callers-tree` unchanged; `--workspace` meta with two repos and honest link status; `limit`/`root` bounds exercised by tests |
| **Assessment** | the P2 contract is complete and fast (3–50 ms per call); the client is wired and statically verified; load-more, persistence, theme and workspace are covered by server tests and page markers, but browser render/layout, 50%-zoom legibility and clipboard actions are still a human step |
| **Improve** | `/api/meta` builds a workspace artifact live when no artifact exists (could be cached); `find` still has no kind filter; cross-repo links need both endpoint nodes on the canvas to be drawn; `coverage` has no per-kind counts (client counts) |
| **Recommendations** | a saved workspace artifact refresh on `visualize --workspace` (or `workspace link` in the launch path); a headless smoke pass in CI (no browser here); a `visualize --check` that calls every endpoint and asserts the page markers; `total` in `callers`; server-side cycle/hole filters |

**Visualize P1 (2026-12-05)**

| Field | Value |
|------|-------|
| **Used** | `ctxspan visualize` HTTP surface: `/`, `/api/meta`, `/api/impact`, `/api/explain`, `/api/callers-tree`, `/api/cycles?limit`, `/api/coverage?include_tests`, `/api/kinds`; the page itself for hubs/holes/modules data |
| **Stage** | Visualize P1 implementation · server measurements on the repository graph · workspace test run |
| **Index** | repo graph 4 590 nodes / 9 841 edges, age ≈ 45 min, not stale; page 232 493 / 266 917 bytes, CSS 24 324 bytes; 7/7 repository holes are `fixtures/` and are hidden by the default filter |
| **Tools** | `/api/impact` (18 targets, file grouping, confidence on all), `/api/explain` (8 outgoing edges, `why`, 13 limitation lines), `/api/callers-tree` depth 3 (46 nodes/56 edges, `partial`), `/api/cycles` (119 total, 113 recursive), `/api/coverage` (7 holes), `/api/kinds` (20 `mod:`, 11 `route:`, 6 `gql:`) |
| **Assessment** | the server contract for the P1 panels is complete and fast (9–33 ms per call); the client is wired and statically verified; the four browser-review defects (V-09/V-13/V-16/V-19) are fixed and covered by static/test markers, but canvas/browser acceptance is still a human step |
| **Improve** | `find` has no kind filter, so discovery needed `/api/kinds`; `cycles` has no server-side recursive filter or per-kind totals; `coverage` returns no per-kind counts (the client counts); `callers` has no `total` for the paging counter |
| **Recommendations** | server-side `include_recursive`/`kind` filters and counts for `cycles`/`coverage`, `total` in `callers`; a headless page smoke test in CI (no browser here); `visualize --check` that calls every endpoint and asserts the markers |

| Field | Value |
|------|----------|
| **Used** | yes: `index --force`, `coverage`, `route-to-data` (all 140 gql + 48 route), `impact` (+`--format json`, `--workspace`), `blast-radius`, `span`, `find`, `callers`, `references`, `explain`, `stats`, `doctor`, `shared --workspace`, `workspace link` |
| **Stage** | product review on live repositories · P-18…P-36 implementation · re-measurement · `cargo test --workspace` regression |
| **Index** | dmp-backend 1684 files → 8249 nodes / 22981 edges (12.3–14.4 s); dmp-frontend 3647 files → 11309 nodes / 27661 edges (17.3–19.6 s); FE↔BE workspace: 31 links |
| **Tools** | `impact` (middleware → 31 route, route config → pages, constants → 50 importers), `route-to-data` (gql: 84 ok / 48 `external` / 8 `no_data`; route: 39 ok / 2 `external` / 2 `no_data` / 5 `test_fixture`), `span` (36 nodes on a Russian-language question), `shared --workspace`, `coverage` (0 holes on frontend), `find`/`explain`/`route-to-data` on `gql_op:<Name>` |
| **Assessment** | impact and the end-to-end UI→API→data scenario are usable for an agent on Express+Apollo+Mongoose and CRA+Apollo; the remainder is contextual resolvers, health/static, ClickHouse and depth >3, not lost edges |
| **Improve** | ClickHouse tables from dynamic SQL; the default depth 3 does not reach far external clients (`getPanelSize` → `external` only with `--depth 4`); `const.ts` yields 447 low nodes (a severity/limit filter in the report is needed); Express middleware order is not modeled |
| **Recommendations** | release v0.10.1 (P-05/P-14 — real PR/publication); a ClickHouse extractor from `sql-builders`; impact aggregation by files/components for broad importers; a shared parse-cache for P-13 |

| Date | Change |
|------|-----------|
| 2026-12-06 | Route extraction quality (v0.10.3): a NestJS comment between decorators no longer clears the pending stack (pipeline-manager 11/14 → 14/14); an Express route is emitted even when its handler is unresolved (`no_handler` instead of a hidden endpoint); `router.all` supported; named-import handlers resolve through the import (fixes `downloadLog` ambiguity); exported object shorthand methods (`module.exports = { async x() {} }`, `export const c = { async x() {} }`) become `fn` nodes, so controller routes get `HANDLES`; dmp-backend routes 48 → 56 (55 with `HANDLES`); «Путь» shows all 460 route+gql ids grouped with counts (no 6-row sample) and filters every match; tests 963/105 |
| 2026-12-06 | P-38 / ADR-035 (also `route_to_data` root→children `CONTAINS` hop): field-level `gql` nodes under the unchanged root (`gql:Query.job.list`, `Mutation.audienceQuery.advertiser.create`) from the mixin's picks/extensions/spreads + literal namespace/scope containers; generated CRUD → `collection:<Model>` `READS`/`WRITES` through a strict service/factory model proof (no proof → `no_data`, inherited methods get no RESOLVES); coverage/`no_resolver`/workspace/span/`/api/kinds` (limit 2000) adjusted; dmp-backend 404 nodes / 325 leaves / 125 roots (61/52/12), P-38 64/113, jobs 1≡4; frontend 114/115, subscriptions 10/10; tests 956 passed / 105 suites / 0 failed; docs EXTRACTORS/NODE_IDS/GOLDEN_GRAPH + ADR-035/P-38 |
| 2026-12-06 | Stale-graph fix: `ctxspan-core/build.rs` hashes all `ctxspan*/src` into `CTXSPAN_EXTRACTOR_FP`, `graph.db` stores it, a different fingerprint forces a full rebuild with a note (an upgraded binary no longer reuses old nodes for unchanged files); visualize `Путь` now loads up to 500 route/gql ids, shows a balanced sample (route/Query/Mutation/Subscription) and filters as you type with `показано N из M` instead of hiding Query behind a 20-id page; live dmp-backend re-indexed to 125 roots, tests 921 passed / 104 suites |
| 2026-12-06 | P-37 / ADR-034: `gql` = root operation field only; nested `extensions` attach with `RESOLVES` (0.90), `subscribe` filter 0.70; namespace naming T1–T6′ (guarded factory), computed enum keys, barrels, client alias `result:` → real root; dmp-backend 140 → 125 roots (61/52/12), phantom 106 → 0, missing 91 → 0, frontend match 30 → 104/107 (114/115 fresh), subscriptions 10/10; data paths kept for 34 shared roots, no client-facing loss; tests 919 passed / 104 suites / 0 failed; docs EXTRACTORS/NODE_IDS/GOLDEN_GRAPH + ADR/P-37 |
| 2026-12-06 | `ctxspan visualize` «Диагностика» is open by default (`<details open>`, `selectTab` no longer closes it, the reopen guard is gone, `:not([open])` hides the tab row); page 306 581 bytes (340 796 with a change set), CSS 30 149, tests 103 suites / 877 passed / `visualize` 27 |
| 2026-12-06 | `ctxspan visualize` UI/UX final browser acceptance: all rounds 1–4b re-run on default / `--files` / workspace servers — no remaining defects (26 fixed), console 0 errors, page 306 907 bytes (341 122 with a change set), CSS 30 094, tests 103 suites / 877 passed / `visualize` 27 |
| 2026-12-05 | `ctxspan visualize` UI/UX round 4b (client-only): a click on a node inside a drawn module or cycle graph keeps the canvas — `TAB_OWNS.node` also owns `module-focus`/`modules`/`cycle` while `modules`/`cycles` keep their own modes, so switching to impact/route/boundary/holes still clears; `TAB_OWNS.node` test markers updated; page 306 907 bytes (341 122 with a change set), CSS 30 094, TTFT 126/164 ms; tests 27 |
| 2026-12-05 | `ctxspan visualize` UI/UX round 4 (client-only): module reload/deep link rebuilds the graph (`applyHashState` async, `hashTabDone`, `await openModule(hash.sel)`, boot awaits the restore, module live region after drawing); `canvasAnchor` makes Back re-draw a node that was only a neighbour on another root's canvas (module/path/cycle/overlay pictures keep the fast path); page 306 646 bytes (340 861 with a change set), CSS 30 094, TTFT 116/152 ms; tests 27 |
| 2026-12-05 | `ctxspan visualize` UI/UX round 3 (client-only): Back/Forward survives the restore (`historyRestoring`/token suppress `pushHistory`+`updateHash`, `applyNavState` awaited); a repo chip keeps the active tab (`keepTab`) and re-scopes the selection (`rootOverride = repoFilter`, chip before `nodeRoot`); blast empty hint follows `affectedMode`; hole chips resync from `#holes-kind`; impact filter summary/legend/help/sort/overlay/handoff read `важность`; all-repos discovery queries every workspace root; page 304 802 bytes (339 017 with a change set), CSS 30 094, TTFT 124/133 ms; tests 27 |
| 2026-12-05 | `ctxspan visualize` UI/UX round 2 (client-only): boundary canvas survives the node-tab selection (`TAB_OWNS.node` + `boundary`); Back/Forward rebuilds module/cycle/route/boundary/neighbourhood pictures and carries `root`; workspace all-repos route/boundary handle `ambiguous` candidates, path is repo-scoped, discovery dedupes `(root, id)`, saved view/hash keep `root`, start card hides behind matches; impact overlay/target keep `root`; all-repos modules/hubs say «Выберите репозиторий…» and per-repo caches reset; `matched_by`/severity Russian, ambiguous files no longer «не найдено»; field suggestions close locally on Esc and select by click/Enter/Space; `ageLongRu` carries 60 minutes; Esc closes `#shortcuts` first; blast empty state, callers note, hole-chip `aria-pressed`, cycle card/crumbs/live region; page 302 144 bytes (336 359 with a change set), CSS 30 094, TTFT 137/159 ms; tests 27 |
| 2026-12-05 | `ctxspan visualize` UI/UX round 1 (client-only): route/path row canvas survives the node-tab selection (`TAB_OWNS.node` owns `row`/`path`); workspace duplicate ids are repo-scoped (candidate `root` in match/suggestion/hole/hub clicks, `(root, id)` dedupe, `репо:` in the card, root-aware explain/callers/blast/load-more); suggestion responses are invalidated by `closeSuggest()`; the first Esc in an open list does not clear the selection; stale banner is Russian with the raw reason in «Подробности», workspace status maps `missing/stale/invalid`, impact source reads `файлы`; header counters follow the repo chip (`весь workspace` aggregate); page 291 412 bytes (325 627 with a change set), CSS 30 021, TTFT 160/162 ms; tests 27 |
| 2026-12-05 | `ctxspan visualize` P2 browser pass 2 (client-only): a deep link to a node outside the saved canvas loads its neighbourhood (`loadNeighbors(hash.sel, 1)`) and keeps the hash node/tab; `dismissOnboarding()` moved into `fillCard(id != null)`, so search/`loadNeighbors`/restore/impact-target selections write the per-repo key and hide the card; tests still 27 |
| 2026-12-05 | `ctxspan visualize` P2 browser-acceptance fixes (client-only, no contract change): per-key request tasks (boot `cycles`/`hubs`/`coverage`/`meta` no longer abort each other; cancel message only on user cancel/same-key replacement), incoming hash wins over the saved view during init (`sel/tab/fsev/fdir/sort/fkind/ffile`), blast without a node shows only its empty state (no impact table/counters/change source), callers continuation painted by the initial loader, initial `--files` impact measures TTFT, edge labels hide at 0.55 while node names stay to 0.2, onboarding dismisses on first action; page 285 609 bytes (319 824 with a change set), TTFT 127/140 ms; tests 27 |
| 2026-12-05 | `ctxspan visualize` P2 (V-21…V-30, [VISUALIZE.md](VISUALIZE.md#product-ux--p2-iteration-2026-12-05)): load-more past the 50-node cap (neighbours/targets/callers, `limit` up to 500, `#walk-limit`), keyboard/ARIA (skip link, focus rings, tab arrows, `/`/`f`/`?`, live region, `aria-current`), semantic zoom + persistent light/dark/system theme (6/6 pairs ≥ 4.5:1), repo identity (`branch · short HEAD`, index age, stale reason, `не git-репозиторий`), per-repo view persistence + `#reset-view`, one affected surface (impact/blast), agent hand-off prompt, `visualize --workspace` + repo chips + `root` filter + cross-repo note, `AbortController` task bar + `#speed`, onboarding/legend/demo; additive `/api/meta` `git/branch/head/stale/stale_reason/index_age_seconds` + `workspace`, `limit` on `neighbors`/`blast`/`coverage`, `root` on 18 endpoints; page 282 812 bytes (317 027 with a change set), CSS 29 917, TTFT 159 ms here / 444 ms on 22 950 nodes; tests 27 |
| 2026-12-05 | `ctxspan visualize` P1 (V-08…V-20, [VISUALIZE.md](VISUALIZE.md#product-ux--p1-iteration-2026-12-05)): grouped/filterable targets with review progress, change-source context, search autocomplete, boundary/route discovery (`/api/kinds`), hub/cycle/hole panels, node-card `Почему?` (`/api/explain`) and blind spots, textual path/caller chains (`/api/callers-tree` depth 3), copy-link/PNG/SVG/Markdown export + print CSS, breadcrumbs/Back/Esc; `cycles?limit`, `coverage?include_tests`, init `source`; page 227–261 KiB, CSS 24 324 bytes; browser-review defects V-09/V-13/V-16/V-19 fixed (compact target rows, wider sidebar, fixtures filter + empty state, right-aligned export menu, path prefill); tests 22 |
| 2026-12-05 | `explain` limitations constants regenerated verbatim from the English `docs/EXTRACTORS.md` (the docs translation left `EXTRACTOR_DOCS` in Russian and broke `limitations_are_verbatim_in_extractors_doc`); `explain` now returns the same English lines as the doc |
| 2026-12-05 | `ctxspan visualize` P0 product UX ([VISUALIZE.md](VISUALIZE.md#product-ux--p0-iteration-2026-12-05)): `/api/meta` returns `root`; start card + `Диагностика` disclosure; the impact form (`--files` without CLI flags); targets-first panel with files, severity chips, collapsed unlinked/advisory; compact severity-first rows with a chain detail; focus 40–150% and `⤢` fit; seeds hidden by default; module list; grouped search and per-tab canvas state. Endpoints and JSON stay additive; page 143–177 KiB |
| 2026-12-05 | Visualize product review — [VISUALIZE_REVIEW_2026-12-05.md](VISUALIZE_REVIEW_2026-12-05.md): 30 findings/backlog items `V-01…V-30` (first screen, impact flow, graph legibility, discovery, scale, a11y); code unchanged |
| 2026-12-05 | All Russian docs translated to English (`AGENTS.md` + 31 pages under `docs/`, including `V0.1`–`V0.8`); code fences, commands, ids and metrics preserved, anchors remapped, internal links checked; the README gained a **Why it exists** block (250 lines) |
| 2026-12-05 | README rewritten (250 lines): a hero with a verified `impact` output on a diff, a short install, `impact` in 60 seconds, MCP/CLI tables; the `impact` manual moved to `docs/IMPACT.md`, the full command reference — `docs/CLI.md`; duplicates and Russian anchors removed |
| 2026-12-05 | Product review minor items: `unlinked_kind` `external`/`test_fixture`; CALLS through a barrel (`export {x} from`, `export * from`) and `this.<field>` from a factory; `gql_op` + `ALIASES` for operations with a shared root field; on dmp: gql 84 ok / 48 external / 8 no_data, route 39/48, `gql_op` 266 |
| 2026-12-05 | Product-review follow-up: P-18…P-36 — mod-seeds and middleware in `impact`, Apollo codegen and route config on the frontend, mixins/Mongoose fields/`this._model` on the backend, `LinkKind::Gql` in the workspace, `route:UI`, Next.js gate, client coverage, test policy, span, `shared/find --workspace`, `doctor`/`impact blind_spots`; re-measurement on dmp: gql 84/140, route 30/48, collections 39/53 |
| 2026-12-04 | v0.10: `ctxspan impact` — change set → route/table/column/env/topic; two passes; `--files/--since/--staged/--working-tree/--stdin`; text/json/markdown |
| 2026-12-04 | v0.9.6: `boundaries` pagination (`offset`, pages of 50, `next_step`) |
| 2026-12-04 | v0.9.5: usage report v6 — `unlinked_kind` (`no_handler`/`no_resolver`/`no_data`) in `route_to_data` |
| 2026-12-04 | v0.9.4: usage report v5 — `boundaries` totals (`imported_by_total`/`imports_total`), `RESOLVES` to `commonResolve` from `queryMixin` (gql holes 0) |
| 2026-12-04 | v0.9.3: usage report v4 — CALLS from an inline route handler, route_to_data prefers route, GraphQL resolver factories, span by plain names |
| 2026-12-04 | v0.9.2: usage report v3 — Fastify does not parse Express files (duplicate `POST /`), synthetic fn for an inline route handler, CALLS through EXTENDS inheritance |
| 2026-12-04 | v0.9.1: usage report v2 — Express named/namespace mount, production handler over spec, ban on test CALLS targets, nested/const GraphQL resolver, Mongo discriminator+alias, `find.total`/`omitted` |
| 2026-12-04 | v0.9: usage report dmp-backend — `find` contains/`matched_by`, CJS `require`, CALLS arrow/object/this/new, graphql-js, Mongo `this._model`, node-config env, non-test route path, no-op `last_index_at` |
| 2026-12-04 | Usage report: fix plan; `status`/`next_step` for empty and incomplete graph-tool responses |
| 2026-12-04 | `ctxspan upgrade` on HTTP 407 retries the request bypassing the proxy and in WSL via `curl.exe` |
| 2026-12-04 | `ctxspan setup` writes the MCP server into `opencode.jsonc` if it exists, and into `$XDG_CONFIG_HOME/opencode` |
| 2026-12-04 | `ctxspan upgrade` installs the latest GitHub Release for this OS in place of the current binary |
| 2026-12-04 | Coverage includes incoming IMPORTS/EXTENDS/IMPLEMENTS; the "Who is affected" button stays pressed |
| 2026-12-04 | Module graph: a circle per component with a 280 gap; on the canvas −, percentage and + |
| 2026-12-04 | `visualize` in WSL opens the Windows browser via `wslview` or `cmd.exe`, not `xdg-open` |
| 2026-12-04 | The `index` root is the cwd with a new `.ctxspan/` or the parent with an existing one; a neighbor outside this tree is not read |
| 2026-12-04 | The indexer does not read `.md`: it is not in the `discover` extension list |
| 2026-12-04 | A GraphQL operation after a `#` comment is indexed; SQL/CH do not cut the line at the index of `to_uppercase` |
| 2026-12-04 | Index panic: `strip_gql_keyword` cuts `query` by bytes at `# Журнал` |
| 2026-12-04 | README: the main path — the downloaded binary and `setup`; the build is separate |
| 2026-12-04 | `scripts/build-binaries.sh` (since 2026-12-06 split per host into `scripts/build-binaries-macos.sh`, `scripts/build-binaries-ubuntu.sh`, `scripts/build-binaries-windows.ps1`): macOS 11+ (two archs), Ubuntu 22.04+ x86_64/arm64, Windows 10/11 x64 |
| 2026-12-04 | Graph page: node marking, import chain, callers, shared edges of simple cycles |
| 2026-12-04 | "On the drawing" hides the edges of the open drawing and writes how many are left |
| 2026-12-04 | Graph page: a node card on click, relation sets, `GET /api/blast`. The list of next features is in VISUALIZE.md |
| 2026-12-04 | `ctxspan visualize`: neighborhood, cycles, hubs, path, holes, boundary. `coverage` reads `line` again |
| 2026-12-04 | Graph page plan: [VISUALIZE.md](VISUALIZE.md), code not started |
| 2026-12-04 | A line at extractors with a tree-sitter node; force index; SQL recall pair 1 of 2 |
| 2026-12-03 | `ctxspan watch`; release workflow on the `v*` tag; overview documents aligned to `.ctxspan/` |
| 2026-12-03 | `boundaries`: IMPORTS across a pkg/crate/mod boundary |
| 2026-12-03 | `shared`: one topic/route/env id in several graphs, without merging databases |
| 2026-12-03 | CI: `.github/workflows/ci.yml` — `cargo test --workspace` and OpenCode plugin tests |
| 2026-12-03 | CLI/MCP response: `stale` if the index is older than an hour or has no `indexed_at` |
| 2026-12-03 | Empty impact: `omitted_by_limit` and `unlinked` in blast_radius, route_to_data and span `limits` |
| 2026-12-03 | `line` node, `source_path`/`source_line` edge, provenance in the response; schema 3. Rust, TS, Axum |
| 2026-12-03 | [GAPS.md](GAPS.md): a comparison of the whole service with the original idea, without code changes |
| 2026-12-03 | `ctxspan setup`: PATH, OpenCode plugin, MCP; `index` creates `.ctxspan/`; span errors are no longer silent |
| 2026-12-03 | The distribution host is still OpenCode; Cursor rules are not part of the product |
| 2026-12-03 | PATH for a ready binary: macOS, Ubuntu, Windows; `cargo install` only builds from sources |
| 2026-12-03 | OpenCode plugin: `ctxspan span` in system before the model; v2 context/compaction and v1 server() |
| 2026-12-03 | `ctxspan span`: anchors → package; empty stdout without a node; E2E data-slice |
| 2026-12-03 | Check: the OpenCode harness is still a plan, `ctxspan span` code not started |
| 2026-10-11 | Context harness plan for OpenCode: `ctxspan span` + a plugin before the LLM; code not started |
| 2026-08-31 | Full MCP restart: serve_started_at = memory_loaded_at 22:27; find v0.8 extractors live |
| 2026-08-31 | v0.8 closed: large OSS + redux/CH-.rs/prepare_typed/Apollo .graphql; acceptance exit 0 |
| 2026-08-31 | Reload again: graph 2269/4463 live; serve_started_at still 30.08 23:58 |
| 2026-08-31 | React RENDERS: skip unique-name on import from an npm package; precision 80% → 100% |
| 2026-08-31 | Readiness canvases: v0.7 AND + precision; history of expert scores 30–31.08 |
| 2026-08-31 | Audit after reload: the v0.7 contract is green; mcp.json still has `--config`; the serve process is from 30.08 |
| 2026-08-31 | Linux musl binary `dist/ctxspan` for WSL (x86_64 static-pie, ~14 MiB) |
| 2026-08-31 | Clarification: P0/P1 = production mode of the core, not the 85 threshold across 9 layers; the checklist is closed with a fixture escape on CH/Mongo |
| 2026-08-30 | MCP after a window restart: coverage + serve_started_at live; dual HANDLES; UsersPage→gql |
| 2026-08-30 | Reload MCP: sqlite 2191/4384 live; the serve process is old (no coverage / serve_started_at) |
| 2026-08-30 | v0.6 #8: unique *Document → gql + CALLS; checklist #1–#8 closed |
| 2026-08-30 | v0.6 #7: mongoose in mongodb-queries; fixture users+orders; no live app |
| 2026-08-30 | v0.6 #6: live CH SELECT 1 / interpol skip; fixture this._connection.query + command DDL |
| 2026-08-30 | v0.6 #5: first-writer `path` on upsert; dual HANDLES Next+Fastify; ADR-030 |
| 2026-08-30 | v0.6 #4: measurement CALLS rust-mini 100% / HANDLES fullstack 100% (9+4 TP, 0 FP) |
| 2026-08-30 | v0.6 #3: coverage CLI/MCP — holes HANDLES / READS\|WRITES / RESOLVES |
| 2026-08-30 | v0.6 #2: serve reload petgraph by indexed_at; stats.serve_started_at / memory_loaded_at |
| 2026-08-30 | v0.6 opened: P0/P1 production mode; #1 document |
| 2026-08-30 | Plan to production: P0 serve freshness + coverage + measurement; P1 live CH/Mongo/Apollo; P2 do not start |
| 2026-08-30 | Stack production-readiness assessment: pilot ~71 on Nest/React/PG/GQL/Express; CH/Mongo fixture |
| 2026-08-30 | MCP after a full restart: blast_radius/route_to_data/neighbors live (ch_table 4, queue BINDS, dual HANDLES) |
| 2026-08-30 | v0.5 closed: #9 embeddings without code; checklist #1–#9 |
| 2026-08-30 | v0.5 #8 OpenAPI spike without a crate: YAML→route without tsc; dual route: with HTTP extractors |
| 2026-08-30 | v0.5 #7 Fastify: get/post/route + register prefix → route HANDLES |
| 2026-08-30 | v0.5 #6 ClickHouse: ch_table/ch_mv/ch_column, not table: PG; client insert/query |
| 2026-08-30 | v0.5 #4 Next.js: App/Pages file path → route + HANDLES |
| 2026-08-30 | v0.5 #3 TypeORM: @Entity table/column + getRepository/InjectRepository READS/WRITES |
| 2026-08-30 | v0.5 #2 Prisma: schema.prisma table/column + client READS/WRITES |
| 2026-08-30 | v0.4.1 unique KafkaTopics + InjectModel; V0.5.md document Prisma/Next |
| 2026-08-30 | v0.4 #1–#9: sequelize+kafkajs, multi --config, incoming route_to_data; a commit per item |
| 2026-08-30 | Reload MCP: stats indexed_at / find fn_role / callers confidence; live Lola/Twenty numbers the same |
| 2026-08-30 | Live dogfood: lola component→route 50 / CALLS→route 225; Twenty+shared route 12, no POST / |
| 2026-08-28 | Follow-up after v0.3.2: denylist logger.error; unique ApiPath enum; orval hop component→route; gql useQuery |
| 2026-08-28 | v0.3.2 #7+#9: lola CALLS→route 35; Twenty route 0 / gql 16; checklist #1–#10 closed; do not start v0.4 |
| 2026-08-28 | v0.3.2 #4: OQ-23 C closed without code (package ApiPath → v0.4/tsc) |
| 2026-08-28 | v0.3.2 #2+#3: Nest PathArg Unresolved skip; same-file const/template |
| 2026-08-28 | v0.3.2 #5: http-client orval `{url,method}` + static template; live lola → #7 |
| 2026-08-28 | v0.3.2 #6: init appends `.ctxspan/` to `.gitignore` |
| 2026-08-28 | v0.3.2 #8 find by design (OQ-25); #10 CONFIG reload MCP vs indexed_at |
| 2026-08-28 | v0.3.2 start: V0.3.2.md + OQ-23…25; checklist #1–#10 up to v0.4 |
| 2026-08-28 | Dogfood all Lola git repos: front route 66 + component 244; OQ-23 not on Lola; CALLS→route 0 |
| 2026-08-28 | OQ-23: Nest path not a literal → false `route:METHOD /`; v0.3.1 without code; MCP #22 after reload ok |
| 2026-08-28 | Follow-up: MCP #22 fields in CLI yes / live MCP no (reload needed); dogfood twentyhq/twenty — route 5, component 203 |
| 2026-08-28 | v0.3.1 #22: MCP UX stats age / callers confidence / find fn_role; checklist #1–#22 closed; do not start v0.4 |
| 2026-08-28 | v0.3.1 #21: Precision fullstack-slice RENDERS 100% / URL 100% (1+1 TP, 0 FP); next #22 MCP UX |
| 2026-08-28 | v0.3.1 #20: OSS boyd999/starter-react-nest — route 1, component 1; next #21 Precision |
| 2026-08-28 | v0.3.1 #19: OQ-22 closed/deferred without code A/B/C; graph-ai 2419 edges, serve 14 ms; next #20 OSS NestJS |
| 2026-08-28 | v0.3.1 #18: semantic invalidation closed without code; without a compiler we do not do it; next #19 OQ-22 |
| 2026-08-28 | v0.3.1 #17: tsc closed without code; heuristics #8–#10 were enough; next #18 |
| 2026-08-28 | v0.3.1 #16: US-1.2 measurement of the second index; 5% unreachable on a tiny fixture; indexer without changes |
| 2026-08-28 | v0.3.1 #15: transitive invalidation CALLS/IMPORTS (re-export 2+ hop) |
| 2026-08-28 | v0.3.1 #14: React.lazy / `component={Cmp}` RENDERS |
| 2026-08-28 | v0.3.1 #13: GraphQL @Subscription + Apollo resolvers map |
| 2026-08-28 | v0.3.1 #12: Nest setGlobalPrefix(ident) same-file string literal |
| 2026-08-28 | v0.3.1 #11: TS class EXTENDS/IMPLEMENTS to a unique `class:`; neighbors + EXTENDS |
| 2026-08-28 | Rule: the plan always includes `index` + reload MCP if the graph changed |
| 2026-08-28 | v0.3.1 #10: bare IMPORTS `pkg:name`; golden v0.3.1-pkg.json |
| 2026-08-28 | v0.3.1 #9: tsconfig paths aliases → IMPORTS; dogfood Recommendations |
| 2026-08-18 | v0.3.1 #8: unique TS method CALLS + optional chaining; dogfood Recommendations |
| 2026-08-18 | v0.3.1 #22: MCP UX stats age / callers confidence / find Type.method (dogfood) |
| 2026-08-18 | v0.3.1 #7: unique Rust method CALLS; dogfood Recommendations |
| 2026-08-18 | v0.3.1 #6: impl fn id `Type.method`, golden `S.m` |
| 2026-08-17 | v0.3.1: #6 Rust impl fn ≠ free fn id; former #6–#20 → #7–#21 |
| 2026-08-17 | v0.3.1 #5: N-10 drop() does not CALL impl Drop |
| 2026-08-17 | v0.3.1 #4: process.env at the module and Class.method, GeekyAnts env-usage |
| 2026-08-17 | v0.3.1 #3: Express mount prefix, GeekyAnts `GET /v0/user/roles` |
| 2026-08-17 | v0.3.1 #2: find `%#Name` / `.method`, MCP description not "Rust only" |
| 2026-08-17 | v0.3.1 #1: V0.3.1.md scope of the debt up to v0.4 |
| 2026-08-17 | v0.3 #8: wrapper(Class.method) HANDLES, GeekyAnts 11 routes, README v0.3 |
| 2026-08-17 | v0.3 #7: v0.3-fullstack golden UI→API→data, blast_radius column→RegisterForm |
| 2026-08-17 | v0.3 #6: http-client fetch/axios CALLS seed route/gql, v0.3-http golden, callees RegisterForm |
| 2026-08-17 | v0.3 #5: react-components RENDERS/USES_HOOK, v0.3-react golden, references UserCard |
| 2026-08-17 | v0.3 #4: graphql RESOLVES, v0.3-graphql golden, route-to-data gql:Query.users |
| 2026-08-17 | v0.3 #3: nestjs-routes HANDLES, v0.3-nestjs golden, route-to-data POST /users |
| 2026-08-17 | v0.3 #2: fixtures/fullstack-slice, v0.3-express golden, route-to-data Express |
| 2026-08-17 | v0.3 #1: ctxspan-extract-express, HANDLES app.get/post |
| 2026-08-17 | #12: OSS dogfood GeekyAnts/express-typescript-postgres, README v0.2 |
| 2026-08-17 | #11: provenance.extractor in Query JSON, advisory, partial test |
| 2026-08-17 | #10: v0.2-blast-radius golden, pg-queries SQL in .rs, column→fn→route |
| 2026-08-17 | #9: env_usage + route_to_data, CLI + MCP, names-only env |
| 2026-08-17 | #8: blast_radius incoming BFS, CLI + MCP, E2E data-slice |
| 2026-08-17 | #7: axum-routes HANDLES, v0.2-axum golden, data-slice Axum stub |
| 2026-07-31 | #6: ctxspan-extract-env, v0.2-env golden, discover env_example_files |
| 2026-07-31 | Backlog v0.3+: TS path aliases, bare IMPORTS, method calls |
| 2026-07-31 | #4: ctxspan-extract-ts (typescript-core) + discover + E2E |
| 2026-07-30 | #3: fixtures/data-slice + v0.2-sql-migrations golden |
| 2026-07-30 | #1.1: invalidation callers by edges (1 hop) |
| 2026-07-29 | #1.1 into the plan: edge invalidation; transitive/semantic → v0.3+ backlog |
| 2026-07-29 | #1: SQLite v2 + incremental index + `--force` |
| 2026-07-29 | V0.2.md + transition to phase v0.2 |
| 2026-07-29 | 12: README + LICENSE; v0.1 criteria complete |
| 2026-07-29 | 11: dogfooding mini-redis |
| 2026-07-29 | 10b: MCP agent hints + N-9 backlog |
| 2026-07-29 | MCP serve (rmcp) + GraphSession + 6 tools |
| 2026-07-29 | petgraph + neighbors CLI |
| 2026-07-29 | fixtures/rust-mini + golden + ctxspan check |
| 2026-07-29 | Query API: find / callers / callees / references / stats |
| 2026-07-29 | CALLS + SQLite graph.db |
| 2026-07-29 | tree-sitter Rust extractor + IMPORTS |
| 2026-07-29 | OQ-22 serve scaling |
| 2026-07-29 | File walk + index discovery |
| 2026-07-05 | Workspace migration |
| 2026-07-05 | init + `.ctxspan/` + config load |
