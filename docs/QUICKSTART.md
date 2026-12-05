# Quickstart — 5 minutes

ctxspan answers one question: **what will this change touch?**
It builds a local graph of your repository (HTTP routes, GraphQL operations, handlers,
SQL tables and columns, Mongo collections, env vars, queues) and answers from a
changed file, a diff, or a node id. One binary, no server, no network after install.

Numbers below come from the bundled `fixtures/fullstack-slice` and
`fixtures/data-slice`; your repository will differ.

## Before you start

- `ctxspan` on `PATH` (see [Install](../README.md#install)) and `ctxspan --help` works.
  Homebrew, the curl installer, Scoop and Docker are covered in [INSTALL.md](INSTALL.md).
- Any repository. Git is not required.
- Nothing else: no database, no daemon, no model.

## 1. `ctxspan index` — build the graph

```bash
$ cd your-repo
$ ctxspan index
Indexed 9 files (skipped 0), 41 nodes, 54 edges in 130 ms → /repo/.ctxspan/graph.db
```

`index` creates `.ctxspan/graph.db` when it is missing. Run it again after code
changes; `ctxspan index --force` rebuilds from scratch, `ctxspan watch` re-indexes
on save. Nothing leaves the machine.

## 2. `ctxspan impact --files <file>` — change → what may be affected

This is the command to run before pushing.

```bash
$ ctxspan impact --files src/users.ts
IMPACT  1 file → 6 affected (depth 3, limit 50, tests excluded, index 2s old)
changed (2)
  fn:src/users.ts#createUser  src/users.ts:1
  fn:src/users.ts#getUser     src/users.ts:5

what to check (6)
 #  DIST  SEV     NODE                                         WHERE                     VIA
 1  1     high    route:GET /api/users/:id                     src/app.ts:8              HANDLES
 2  1     high    route:POST /api/users                        src/app.ts:7              HANDLES
 3  1     high    column:public.users.user_id                  migrations/001_users.sql  WRITES
 4  1     high    table:public.users                           migrations/001_users.sql  WRITES
 5  1     low     mod:src/app                                  src/app.ts                IMPORTS
 6  2     medium  component:src/RegisterForm.tsx#RegisterForm  src/RegisterForm.tsx:4    CALLS

advisory: Static analysis only. Files without graph nodes are listed in
unmatched_files; an empty affected list is not proof that nothing is affected.
```

Read it as two directions: **dependents** (`high`: who handles or imports the
changed code) and **effects** (`WRITES`/`READS`: what the changed code touches).
`--format markdown` prints a table ready for a PR comment; `--format json` is the
stable `ctxspan.impact.v1` contract.

Variants:

```bash
git diff --name-only origin/main | ctxspan impact --stdin
ctxspan impact --since origin/main --format markdown
ctxspan impact --working-tree --include-tests
```

In a pull request this runs automatically: the composite action posts one
updated comment, the job summary and an artifact — see [CI.md](CI.md).

Files with no nodes in the graph are listed in `unmatched_files` — check the path
is repo-relative and known to `ctxspan find`. Use `--depth` / `--limit` to widen
or narrow the walk.

## 3. `ctxspan route-to-data "<METHOD /path>"` — route → handler → data

```bash
$ ctxspan route-to-data "POST /api/users"
{"depth":3,"edges":[
   {"confidence":0.9,"dst":"fn:src/users.ts#createUser","kind":"HANDLES",
    "provenance":{"extractor":"express-routes","file":"src/app.ts","line":7},
    "src":"route:POST /api/users"},
   {"confidence":0.85,"dst":"table:public.users","kind":"WRITES",
    "provenance":{"extractor":"pg-queries","file":"src/users.ts","line":2},
    "src":"fn:src/users.ts#createUser"},
   {"confidence":0.85,"dst":"column:public.users.user_id","kind":"WRITES", …},
   {"confidence":0.7,"dst":"route:POST /api/users","kind":"CALLS",
    "provenance":{"extractor":"http-client","file":"src/RegisterForm.tsx","line":6},
    "src":"component:src/RegisterForm.tsx#RegisterForm"}],
 "origin":"route:POST /api/users","partial":false,"status":"ok"}
```

(Values rounded and `…` marks an omitted edge; the real output is one line of JSON.)

Read `origin` → `HANDLES` → `READS`/`WRITES`, then `CALLS` edges into `origin` for
the UI or service that calls the route. GraphQL works the same way:
`ctxspan route-to-data "gql:Query.users"`.

## 4. `ctxspan coverage` — what the graph knows it does not know

```bash
$ ctxspan coverage   # in fixtures/data-slice
{"holes":[{"id":"table:public.orders","kind":"table","missing":"READS|WRITES",
           "name":"orders","path":"migrations/003_orders.sql"}],
 "summary":{"collection_without_reads_writes":0,"gql_without_resolves":0,
            "route_without_handles":0,"table_without_reads_writes":1,
            "total_holes":1}}
```

Holes are routes without a handler, GraphQL operations without a resolver, and
tables/collections nothing reads or writes. A hole means **"not found"**, not
"nothing to check": fix the extractor or the pattern, then re-index.

## Reading any answer

| Field | Meaning |
|---|---|
| `path` / `line` | where the extractor saw it |
| `confidence` | edge confidence, 0–1 |
| `partial`, `omitted_by_limit` | cut by depth/limit — raise `--depth` / `--limit` |
| `unlinked`, `unlinked_kind`, `next_step` | why the answer is thin, and what to try next |
| `stale` | index older than an hour — re-run `ctxspan index` |
| `advisory` | static-analysis caveat; it is always there |

The product keeps two rules: it never says a change is harmless, and it never
calls a list complete. Env values are never stored, only names.

If an answer is empty:

- `status: not_found` → try `ctxspan find <name> --contains`;
- `status: ambiguous` → pass the full id printed by `find`;
- an empty `holes` list is a statement about this index, not a guarantee.

## Try the bundled demo

```bash
cargo build -p ctxspan     # once, from this checkout
bash scripts/demo.sh       # 4 questions on two fixtures; temp dir, no network
```

`--keep` keeps the temp dir and prints its path; `--strict` turns a skipped step
into a failure. The script exits non-zero on any real failure, so CI can gate on it.

## Next

- MCP in OpenCode, Cursor, Claude Code, VS Code — [CONFIG.md](CONFIG.md);
- `ctxspan watch`, `ctxspan visualize`, `ctxspan span`;
- multi-graph answers — `ctxspan shared` / `--config` in [CONFIG.md](CONFIG.md).
