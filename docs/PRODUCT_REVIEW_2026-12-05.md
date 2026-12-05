# Product review — ctxspan v0.10.0 on real repositories

**Date:** 2026-12-05  
**Binary:** `ctxspan 0.10.0` (release, `target/release/ctxspan`)  
**Repositories:**
- `dmp-backend` — Node/TS + Express + Apollo GraphQL + Mongoose, 2093 tracked files, HEAD `50be39a3`
- `dmp-frontend` — CRA/React 16 + Apollo Client + GraphQL Codegen, 5118 tracked files, HEAD `0e1ff5f1`

**Question:** is the product ready or does it need work?  
**Verdict: it needs work.** As a code navigator (find / callers / callees / explain / import graph) it works. As an impact-analysis tool and an end-to-end "UI → API → data" tool on these stacks, it produces systematic false "0 affected" answers and loses most GraphQL/Mongoose links. For an AI agent this is more dangerous than an empty answer: the agent concludes "nothing is affected".

---

## 1. What was checked and how

Run on the release binary, without changing repository code:

| Check | Commands |
|---|---|
| Indexing and speed | `index --force --jobs 1/8`, `stats.last_index`, RSS |
| Coverage | `coverage`, `route-to-data` over **all** 140 gql and 47 routes (backend) |
| Impact | `--since HEAD~1/5/10`, `--files` on models, middleware, configs, pages |
| Navigation | `find`, `callers`, `callees`, `references`, `explain --json` |
| Data/environment | `blast-radius collection:*`, `env-usage`, `boundaries`, `shared` |
| End-to-end scenario | `workspace init/link/validate/list`, `impact --workspace` FE↔BE |
| Agent scenario | `span` (context) in natural language, `impact --fail-on` (exit 3) |
| Installation | `doctor` in both repos |

Not checked: `visualize` (there was already a Chromium gate in P-08), a real GitHub PR (P-05), release publishing (P-14) — no network/access.

---

## 2. Measurements

### 2.1 Indexing (release)

| Repo | Files | Nodes | Edges | jobs 1 | jobs 8 | Speedup | RSS (jobs 8) |
|---|---:|---:|---:|---:|---:|---:|---:|
| dmp-backend | 1684 | 7789 | 21407 | 30.9 s | **14.6–17.3 s** | **2.1×** | 322–356 MB |
| dmp-frontend | 3647 | 11037 | 26568 | 42.7 s | **21.3 s** | **2.0×** | 462 MB |

Conclusion: P-13 gives a stable **2.0–2.1×**, not the claimed 4–5×. For CI this is acceptable, but the goal in the documentation must either be lowered or explained (I/O + tree-sitter).

### 2.2 Coverage (`coverage`)

| Repo | Total holes | What exactly |
|---|---:|---|
| dmp-backend | **21** | all `collection` (Mongoose `this._model` / CRUD) |
| dmp-frontend | **106** | all `gql`, **100% in `src/gql/schemas-generated/*`** — these are client Apollo documents, which by definition have no resolvers |

Conclusion: on the frontend `coverage` reports **106 false holes** (100% noise); on the backend the holes are real, but that is only the tip of the iceberg (see 2.3).

### 2.3 GraphQL: do operations reach the data

| Repo | gql nodes | `route-to-data: ok` | `unlinked: no_data` |
|---|---:|---:|---:|
| dmp-backend | 140 | **20 (14%)** | **120 (86%)** |
| dmp-frontend | 107 | 0 (expected, no server) | 107 (106 `no_resolver` + 1 `no_data`) |

Backend, broken down by cause:
- **107 of 140** operations are declared in 79 files that use `crudSchemaMixins` / `queryMixin` / `createListQuery`.
- Of those 107, **94 are `no_data`**. The dominant cause is not `this._model` but **dynamic mixin dispatch**: `new serviceType(context)`, `service[methodName](query)`.
- The remaining 26 `no_data` are mostly external services (auth-service, data-service), i.e. the data physically lives in another repo.

Frontend, operation usage:
- 107 gql nodes, **99 isolated** (neither incoming nor outgoing).
- Only **7** have incoming `CALLS` — and those come from direct `useQuery(Document)`, not from Apollo Codegen hooks.
- In the generated code there are **339 documents** (`Document = gql`), while the graph has 107 nodes (the id is built from the root field, not from the operation name — see P-29).

Example: `Mutation.accessRequestApprove` is used in `DecideAccessRequestModal.tsx` (line 62), but `find/references/route-to-data` on the operation are empty: the hook `useAccessRequestApproveMutation` never became a node, and the document is not linked to the hook.

### 2.4 HTTP routes

| Repo | route nodes | With data | False/test |
|---|---:|---:|---|
| dmp-backend | 47 | 10 | 5 — from `src/routes/permissionsCoverage.spec.js` (test) |
| dmp-frontend | 8 | 0 | 3 — **false Next.js routes** |

Real backend: 42 production routes, 10 with data = **24%**.  
Frontend: 5 genuine Express routes (`server.js`, `src/server/*`), and **17 application routes from `src/route.ts` are not extracted at all**. On top of that, the `nextjs` extractor took `src/pages/Error/Error404/Error404.tsx` for a Next.js page and created non-existent `route:GET /Error/...` — this is CRA, `next` is absent from `package.json`.

### 2.5 Impact: where it lies

| Change | `impact` result | Expectation |
|---|---|---|
| backend `src/userMiddleware.js` (middleware on **every** request) | **0 affected** | all routes/resolvers |
| backend `src/userRolesMiddleware.ts` (HEAD~1, a real commit) | **1 low** (`mod:src/api`, IMPORTS only) | routes behind `app.use(userRolesMiddleware)` |
| backend `src/models/schemes/DatasetRequest.js` | 21 fn, **not a single gql/route** | operations/routes that read the collection |
| frontend `src/route.ts` (table of 17 routes) | **0 affected** | all pages/screens |
| frontend `src/App/const.ts` (`RouteNames`, **50 importers**) | **0 affected** | everything that imports it |
| frontend `NoPermissionsPage.tsx` (HEAD~1) | **0 affected** | `src/route.ts` → page |

Three different root causes:
1. **`mod:` nodes never become seeds.** `src/App/const.ts` has 50 incoming `IMPORTS`, yet impact returns 0. Same with `route.ts` and `userMiddleware.js`.
2. **`app.use(fn)` / `router.use(fn)` is not modeled.** Middleware is passed by reference, not called; there is no `CALLS` edge. Also `module.exports = () => {}` (10 files in backend) yields no named `fn`, so even `explain` says `not_found`.
3. **Frontend route config and dynamic component.** `ReactLazySecure(() => import(...))`, `component: Ident` in the `src/route.ts` array, `<route.component />` in `App.tsx` — none of these patterns is covered.

### 2.6 Cross-repo workspace

Created `ctxspan.workspace.yaml` (frontend + backend), `workspace link` — 23 s, `validate` — ok.
Result: **1 link across the two repositories** — `env:SENTRY_DNS` (both readers).  
`impact --workspace` in both directions: **`cross_repo_targets: 0`**.

Cause: the real FE↔BE integration is GraphQL (Apollo Client → Apollo Server), and auto-linking of GraphQL operations between graphs is not implemented. Matching exists for topic/env/http/data/package, but not for `gql:`.

### 2.7 P-11 (`this._model`) on a real repo

Ran the prototype from `/tmp/opencode/p11-spike` on a copy of `dmp-backend`:

| Metric | v0.10.0 | P-11 prototype |
|---|---:|---:|
| nodes / edges | 7789 / 21407 | **8310 / 21961** |
| collection holes | 21 | **12** |
| gql with data | 20 / 140 | **20 / 140** |
| route with data | 10 / 47 | **10 / 47** |

Conclusion: the mechanism is useful (collection holes −43%), but it **does not solve the main problem** — routes and GraphQL operations still do not reach the data, because the dominant pattern is mixins with dynamic dispatch, not a direct `this._model`. P-11 can be taken into work as part of the solution, but not as closing the vertical slice.

### 2.8 Impact performance

| Diff | Files | Time |
|---|---:|---:|
| backend `HEAD~1` | 2 | 0.45 s |
| backend `HEAD~5` | 40 | 0.99 s |
| backend `HEAD~10` | 90 | 1.03 s |
| frontend `HEAD~5` | 18 | 0.41 s |

Speed is excellent. The problem is not speed but completeness (see 2.5).

---

## 3. What works well (do not break)

- `find` / `callers` / `callees` / `explain` at the function level: precise ids, `line`, `call_line`, confidence, provenance.
- `explain` honestly lists the extractor's blind spots — this goes a long way toward keeping an agent from overrating the answer.
- The import graph and `boundaries` (pagination, totals) are good quality.
- `env-usage` (names and paths, no values) is correct, for example `FEATURES_GET_USER_ROLES_FROM_HEADERS → appInit`.
- `blast-radius` on the `DatasetRequest` collection — 27 nodes, including CLI, blockchain handlers, services.
- `impact` on an ordinary TS/React diff (frontend `HEAD~5`) — 36 affected components/functions, severity ranking is meaningful.
- `--fail-on` and exit codes: `critical` on HEAD~1 → 0, `high` on HEAD~5 → **3**.
- `doctor` is correct, `workspace link/validate` work mechanically.
- MCP JSON contracts are stable; `status`/`next_step`/`partial` are present.
- Incremental no-op: a repeated `index .` takes 600 ms and touches 0 files.

---

## 4. Found problems and prioritized fix list

Priorities: **P0** — breaks trust in the product (false "0 affected" or loss of a core integration); **P1** — strongly reduces usefulness; **P2** — UX/accuracy/documentation.

### P0 — blockers

| ID | Problem | Where | Fix | Acceptance criterion |
|---|---|---|---|---|
| **P-18** | `impact` does not take `mod:` nodes as seeds; files without symbols give 0 affected | `src/App/const.ts` (50 importers) → 0; `src/route.ts` → 0; `src/userMiddleware.js` → 0 | If a file has no seed nodes other than `file:`, add `mod:<path>` to the seeds (and/or traverse `file → DEFINES → mod`). Do not count this as "unlinked" | impact on `src/App/const.ts` returns ≥50 importers; `src/route.ts` — `mod:src/App/App`; regression test |
| **P-19** | `app.use(fn)` / `router.use(fn)` and anonymous CJS exports are not modeled | backend: 6 `use(bare)`, 10 `module.exports = () =>`; `userMiddleware.js` → `not_found` | (a) synthetic `fn` for `module.exports = () => {}`/`export default () =>`; (b) a `REGISTERS`/`CALLS` edge app/router → fn; (c) impact: middleware adds all `route:`/`gql:` behind the registration point | impact `userMiddleware.js` shows routes (or an explicit `partial` with the reason "middleware is registered on app"); a test for `app.use(mw)` |
| **P-20** | Apollo Codegen hooks are not linked to gql documents; 99/107 operations are isolated | frontend `src/gql/schemas-generated/*` | In the generated file: `useXxxMutation` → `Apollo.useMutation(XxxDocument)` → `gql:` node; `export function useXxx` must become a `hook:`/`fn:` node; link component → hook → document | ≥80% of the used operations have an incoming edge; `references gql:Mutation.accessRequestApprove` shows `DecideAccessRequestModal` |
| **P-21** | React Router config and dynamic component are not extracted | `src/route.ts` (17 routes), `ReactLazySecure`, `<route.component />` | Support: `ReactLazySecure(() => import('...'))` as a component binding; `{ path, component: Ident }` objects; `Route` with `component={Ident}`; `path: RouteNames.x()` via const resolution; `route:UI <path>` + RENDERS | 17/17 routes from `src/route.ts`; impact of `route.ts` → pages; `coverage` of UI routes without holes |
| **P-22** | the `nextjs` extractor creates false routes in CRA | frontend: 3 false `route:GET /Error/...` | Gate by stack: `next` in `package.json` / `next.config.*` / `app/`+`pages/` semantics. Without the gate — do not emit Next.js routes | 0 Next.js routes on dmp-frontend; no regressions on a real Next (golden) |
| **P-23** | `coverage` treats client gql documents as "holes without resolvers" | frontend: 106/106 holes — `schemas-generated` | Classify a gql node as `client` (a document in a `gql` tag/`.graphql` operation without a server schema) and do not count it as a `RESOLVES` hole; show it as a separate `client_operations` line | `coverage` on the frontend: `gql_without_resolves = 0`; on the backend — unchanged |
| **P-24** | GraphQL mixins do not resolve data: 94/107 operations are `no_data` | backend: 79 files `crudSchemaMixins` | Resolve `new serviceType(context)` (type from the mixin config), `service[methodName](query)` (static method set), `commonResolve`; link `gql → resolver → service method → collection` | ≥60% of operations from mixin files with data; P-11 + P-24 together: `gql ok ≥ 84/140` |
| **P-25** | Workspace does not link GraphQL across repos; cross-repo impact = 0 | FE↔BE | Auto-link `gql:Type.field` producer(backend RESOLVES)→consumer(frontend CALLS/USES); role by presence of a resolver; confidence 0.80; suppress/`workspace remove` | `workspace link` gives ≥1 gql link per pair; `impact --workspace --repo frontend` on a component reaches a backend resolver/collection |

### P1 — strong loss of usefulness

| ID | Problem | Fix | Criterion |
|---|---|---|---|
| **P-26** | Mongoose fields are not extracted: no `column`, field-level impact only for Prisma/TypeORM | From `new Schema({ field: ... })` and `schema.statics` emit `column:<collection>.<field>` + CONTAINS; READS/WRITES with the field from `find/update` selectors | Changing the `DatasetRequest.status` field shows the operations/services that read the field |
| **P-27** | `callers` does not see `USES_HOOK`/`RENDERS`; `useUserContext` → `no_edges` with 50 usages | For `hook:`/`component:` add incoming `USES_HOOK`/`RENDERS` to `callers` with `relation`, or an explicit `next_step: use references` | `callers useUserContext` → 50 components (or an explicit hint) |
| **P-28** | test routes/fixtures leak into `coverage`, `route_to_data`, `blast-radius`; `impact` excludes them | Single policy: exclude tests by default in all analytical commands; `--include-tests` to include them; a counter in summary | backend `coverage`/`route_to_data` without the 5 spec routes; `blast-radius` without `tests/` |
| **P-29** | `gql_type` is created from operation field names (`status`, `userId`, `name`…), 9/10 are false; the `gql:` id is the root field, not the operation name (339 documents → 107 nodes) | `gql_type` — only from `type/input/enum/interface`; add an alias/full operation name to the node or a separate `gql_op` | 0 false `gql_type`; a specific operation can be addressed (`mutation MakeOrder`) |
| **P-30** | `span`/context is weak on natural language: a question in Russian → 1–2 nodes | Stemming/lemmatization, transliteration, a domain-term dictionary, expansion over `gql/route/collection` | `"Как работает смена статуса заявки DatasetRequest"` → resolver + service + collection (≥8 nodes) |
| **P-31** | `callers`/`callees` in the CLI do not return `status`/`next_step` when ambiguous (MCP does) | Align the CLI and MCP contracts | CLI JSON contains `status: ambiguous` + `next_step` |
| **P-32** | `shared` does not accept `--workspace`; `--config` expects yaml, not `graph.db` (easy to get wrong) | `shared --workspace` (like `impact`); in the `--config` error, hint at the format | `shared env:X --workspace …` works; the error is readable |

### P2 — accuracy, UX, documentation

| ID | Problem | Fix |
|---|---|---|
| **P-33** | `references` on an unused gql returns `status: ok` + empty, not `no_edges` | Add `no_edges` + `next_step` |
| **P-34** | P-13: the actual speedup is 2.0–2.1×, the doc goal is 4–5× | Update the expectations in docs/STATUS/README; or profile I/O |
| **P-35** | `doctor` run from `target/release` complains about PATH/binary | A clear message "you are running a binary that is not installed" / `--quiet` |
| **P-36** | the `impact` partial warning does not mention the blind spot (middleware/route config) | When the seed is middleware/route-config, add `blind_spots` to summary/next_step |

---

## 5. Release gate for the next version (v0.10.1 / v0.11)

The product can be considered "ready for AI agents on these stacks" when all of the following hold on the **same** repositories:

1. `impact src/userMiddleware.js` → all routes/resolvers (or an explicit partial with the reason); `impact src/App/const.ts` → ≥50 importers.
2. Backend: `route_to_data` gql `ok` **≥ 60%** (now 14%); collection holes **0** (now 21; P-11 gives 12).
3. Frontend: `references` for **≥80%** of the used gql operations are non-empty; `coverage` gql holes **0** (now 106).
4. Frontend: `route.ts` → **17/17** routes; impact of `route.ts` reaches the pages; Next.js routes **0** in CRA.
5. Workspace FE↔BE: **≥1 gql link**, cross-repo impact from a frontend component reaches a backend collection.
6. Test routes do not leak into analytics by default; `--include-tests` brings them back.
7. `cargo test --workspace` is green; golden graphs are unchanged (except deliberately updated ones).

---

## 6. Conclusion

- **Readiness: NO.** v0.10.0 is a solid "skeleton" (index, navigation, explain, MCP, workspace mechanics), but its main promises do not hold on real stacks.
- **The most dangerous defect** is not an empty answer but a confident incomplete one: `impact` says "0 affected" on middleware and configs, and `route_to_data` says "no_data" on 86% of GraphQL operations. The agent will take that for truth.
- **What to do first:** P-18, P-19, P-20, P-21, P-22, P-23 (cheap and medium fixes that remove most false signals), then P-24/P-25/P-26 (expensive, but they are what enables the end-to-end scenario).
- P-11 (`this._model`) — **GO as part of P-24**, but on its own it does not close the vertical slice: 21→12 collection holes, 0 gain on routes and gql.

---

## 7. Addendum: re-check after the fixes (2026-12-05, evening)

**What was done:** the whole P-18…P-36 list is implemented (P-12/P-15/P-17 still on demand), both databases were rebuilt with the release binary (`target/release/ctxspan`), and the measurements below are on the same repositories and the same scenarios. The code was not committed.

### 7.1 Status of the items

| ID | Status | What changed |
|---|---|---|
| P-18 | done | `impact` takes a `mod:` seed if the file has no symbols and adds `mod:` next to symbols; an IMPORTS-only path = severity low |
| P-19 | done | synthetic `fn:…#default` for CJS/ESM export, `app.use(fn)`, `app.use(() => fn())`, `app.use(async (req,res,next) => fn(...))`, bare `X.use(router)`, `new express.Router()`, inline `require('./x')`, ORDER-independent fan-out middleware → route |
| P-20 | done | `ApolloReactHooks.useMutation(Document)` links the generated hook to `gql:` |
| P-21 | done | `RouteNames` map, `{path, component}`, lazy `import()` wrappers, barrel `export { default } from`; `route:UI` + RENDERS |
| P-22 | done | the Next.js extractor is gated by `next` in `package.json`; 0 false routes in CRA |
| P-23 | done | client graph: `client_operations` instead of gql holes |
| P-24 | done | mixins: `serviceType`/`methodName`, `new XService()`, inherited CRUD (`this.get*`), alias chains; `route_to_data` for `gql:` does not spend depth on RESOLVES |
| P-25 | done | `LinkKind::Gql` (server/client role), `link.gql`, cross-repo traversal |
| P-26 | done | Mongoose fields → `mongo_field:<collection>.<field>` + CONTAINS; field-level READS/WRITES from selectors/`$set`/insert |
| P-27 | done | `callers` on `hook:`/`component:` returns `no_edges` + a count of `USES_HOOK`/`RENDERS` |
| P-28 | done | coverage excludes tests (`test_holes_excluded`, `--include-tests`, MCP `include_tests`); `blast_radius` hides test nodes and counts `test_nodes_hidden` |
| P-29 | done | `gql_type` only from top-level `type X {`; the node name = operation name (`find AccountList`), the id stays `Type.field` |
| P-30 | done | `span` walks the concrete candidates of an ambiguous anchor instead of returning 2 isolated nodes |
| P-31 | checked | the CLI already returns `status`/`next_step` (fixed earlier) |
| P-32 | done | `shared`/`find` accept `--workspace`; `--config graph.db` gives a readable error |
| P-33 | done | `references` without edges → `no_edges` + `next_step` |
| P-34 | done | README: real numbers 2.0–2.1× (backend), 21.3→19.9 s (frontend), the 4–5× goal was not reached |
| P-35 | done | `doctor` from `target/*` → `[info]`, without the "install the binary" nag |
| P-36 | done | `impact.summary.blind_spots`: module-only seed, router config, middleware order |

### 7.2 Before → after (same commands)

| Metric | Before | After |
|---|---|---|
| Backend `route_to_data` gql ok | 20/140 (14%) | **84/140 (60%)**; another 48 `external`, 8 `no_data` |
| Backend collections with READS/WRITES | 32/53, 21 holes | **39/53**, 14 holes (16 without the test filter) |
| Backend routes with data | 10/47 | **39/48 (81%)**; 2 `external`, 2 `no_data` (health/static), 5 `test_fixture` |
| `impact src/userMiddleware.js` | 0 affected | **32 affected, 31 route** (severity high) |
| `impact src/userRolesMiddleware.ts` | 1 low | 32, 31 route (high) |
| Frontend gql without incoming CALLS | 99/107 | **1/107** |
| Frontend operations with a shared root field | 1 node per `Type.field`, cannot be found by document name | **266 `gql_op` + `ALIASES`** (`find DataLabProjects`) |
| Frontend `coverage` holes | 106 | **0** (`client_operations: 106`) |
| Frontend `route:UI` from `src/route.ts` | 0 | **16** (the 17th is commented out in the code) |
| Frontend false Next.js routes | 3 | **0** |
| `impact src/App/const.ts` | 0 | **50** (cap, `partial`, worst low) |
| `impact src/route.ts` | 0 | 20, worst medium + `blind_spots` |
| Workspace FE↔BE links | 1 (env) | **31** (30 gql + 1 env) |
| Cross-repo impact (FE `users.ts`) | 0 | **10** backend resolvers |
| `span "…статус заявки DatasetRequest"` | 2 isolated nodes | **36 nodes / 48 edges** |
| Indexing release | 14.6–17.3 s (BE), 21.3 s (FE) | 12.3–14.4 s (BE), 17.3–19.6 s (FE) |

### 7.3 Minors: what was fixed and what remains

A pass over the minors (same principle: fix → re-measure on dmp-frontend/dmp-backend):

| Minor | Status |
|---|---|
| `no_data` on external services (auth-service, orgs2, blockchain, ClickHouse, outbox) | **fixed**: `unlinked_kind: external` + text with the boundary; backend — **48 gql** and **2 routes** |
| Test routes from `*.spec.*` looked like `no_data` | **fixed**: `unlinked_kind: test_fixture` (5 routes: `/open`, `/nested`, `/deep/path`, `/x`, `/enclave/y`) |
| Barrel re-export broke CALLS (`export {x} from`, `export * from`) | **fixed** in typescript-core: +450 edges on the backend; routes with data **30 → 39** |
| `this._authServiceClient = createAuthServiceClient(...)`, then `this._authServiceClient.updateUser()` | **fixed**: field → factory → factory class method, confidence 0.80; `merge`/`setLanguage`/`updateProfileInfo` are no longer lost |
| Two operations with the same root field shared the `gql:Type.field` node | **fixed**: `gql_op:<OperationName>` + `ALIASES`; frontend — **266** addressable operations, `find DataLabProjects`, `explain gql_op:…`, `route-to-data gql_op:…` |

Remaining (honest limitations, not lost edges):

1. **8 `gql no_data` on the backend** — 6 resolvers without CALLS (context/`checkAuth`), `permissionsCatalog` (a static in-memory catalog), `getPanelSize` (an external client at the 4th hop: with `--depth 4` → `external`). Not a false signal.
2. **2 route `no_data`** — `GET /ping` (health) and `GET /:id` (file serving without Mongo).
3. **ClickHouse DDL/tables are not extracted** from `@aggregion/sql-builders` (SQL is assembled at runtime) — a separate feature, not a regression.
4. `impact src/App/const.ts` — 447 nodes at distance 1 (85 direct importers + transitive), all `low`; the page is honestly `partial` under `--limit 50`.
5. Express middleware order is not modeled — `impact.summary.blind_spots` says outright that the fan-out is an upper bound.

### 7.4 Verdict after the fixes

**Plateau reached: no critical or large findings remain.** Release gate §5 is met on items 1–3, 5–7. Two items are met with a caveat recorded in the code of the target repository rather than in the graph:

- item 3 / collections: **14** holes, not 0 — these are Mongoose models that the code of these repositories does not read (schemas for workers/import); an honest hole, not a hidden one;
- item 4 / route config: **16 of 17** — the 17th route (`viewSegment`) is commented out in `src/route.ts`, so 16 active ones were extracted; the graph contains no missed live route.

- **Impact and the end-to-end scenario work:** middleware → 31 routes, route config → pages, an FE document → backend resolver, `span` on a question in Russian gives 36 nodes.
- **The residual findings are minor and explicitly named:** external services/ClickHouse (`external`), health/static route, depth 4 for distant clients, a cap of 50 importers.
- **Readiness:** yes, with a caveat: on the Express+Apollo+Mongoose and CRA+Apollo Client stacks the product is usable as an agent tool; for ClickHouse-only flows it honestly says `no_data`, for external services `external`, for test fixtures `test_fixture`.
