# Extractors — graph-ai

The plan of modules that pull nodes and edges out of code and configs.  
**Target stack v0.2–v0.3:** PostgreSQL, MongoDB, React, Express, NestJS, GraphQL.  
Scope of the current version: [V0.7.md](V0.7.md). [V0.6.md](V0.6.md) is closed (#1–#8). [V0.5.md](V0.5.md) is closed. **v0.4** / **v0.4.1** are closed.

Common trait (draft):

```rust
trait Extractor {
    fn name(&self) -> &str;
    fn extract(&self, ctx: &ExtractContext) -> ExtractResult; // nodes + edges
}
```

---

## Languages

### rust-core (v0.1, P0)

**What it extracts:** File, Module, Function, Struct, Enum, Trait, Impl, Const, Use/import.

**Source:** tree-sitter (rust grammar), AST walk.

**Edges:** DEFINES, IMPORTS, CALLS (best effort), REFERENCES (text match + scope).

**Confidence:**
- DEFINES, IMPORTS (explicit `use`) — 0.95+
- CALLS (a direct call `foo()`) — 0.85–0.95
- CALLS via a trait / macro — 0.3–0.6 or skipped

**Limitations:** `macro_rules!`, `include!`, trait objects, `dyn`, async trait. Simple-name CALLS does not target a `fn` from an `impl` (N-10). An impl method: `fn:crate::mod::Type.method`. Method / UFCS CALLS — unique-name on `Type.method` (ambiguous → no edge).

---

### typescript-core (v0.2, P0)

**What:** Module, Function, Class, Interface, Type, Import/Export.

**Source:** tree-sitter typescript / javascript.

**Edges:** IMPORTS, CALLS, EXTENDS, IMPLEMENTS.

**Confidence:** lower than Rust because of dynamic import and `require()`; barrel re-exports (`export {x} from`, `export * from`) now give IMPORTS to the defining `fn:`/`class:`, so an import through `index.ts` does not break CALLS.

**Limitations:** relative IMPORTS, `tsconfig` `paths` (+ `baseUrl`, JSONC, relative `extends`), bare IMPORTS → `pkg:name` (without `node_modules` / version / `fn` from the package). **CommonJS:** `require('spec')` (including side-effect and `require(...).default`) gives IMPORTS to `mod:`/`pkg:`; `const X = require('./x')`, `const {a, b} = require('./x')` and `import * as X` additionally give IMPORTS to a `fn:`/`class:` with the same name in the target file. Method CALLS: unique-name to `fn:file#Class.method` (`obj.foo()` / `obj?.foo()` / `User.save()`, confidence 0.85); ambiguous → no edge; test/spec targets do not take part in the unique-method fallback (otherwise `FakeModel.find` intercepts a production call); **inheritance:** if a type has no method of its own, it is looked up along the `EXTENDS` chain (`class Child extends Base`, `new Child().create()` / `this.create()` → `Base.create`, confidence 0.85); `this.foo()` resolves to a method of the current class (0.90); `new X().foo()` and `const x = new X(); x.foo()` — by the type of the local variable; a free `fn:file#foo` does not take part in a unique `.foo`. CALLS from `export const handler = async () => {}` / `exports.handler = fn` / an object literal `field: { resolve() {} }` / `field: () => {}` / `const X = { resolve() {} }` / resolvers inside `fields: () => ({...})` are attributed to that fn. Bare `obj.error()` / `this.logger.warn()` without a type hint do **not** bind to the single `.error`/`.warn`/`.log`/… in the graph (`CommandLogger.error`); a typed `CommandLogger.error()` stays. Subscript / computed — skip. EXTENDS/IMPLEMENTS: a unique `class:` in the seed (same-file, otherwise exactly one `#Name`), confidence 0.90; `interface` is not a kind. **Barrel re-export:** `export { x } from './mod'` gives IMPORTS from the barrel `mod:` to the `fn:`/`class:` in `./mod`; `export * from './mod'` — to all named `fn:`/`class:` of that file (except `default`). An import through a barrel resolves in one hop (`import { x } from './barrel'` → `fn:` in the target module, confidence 0.85). **Class fields:** `this._client = createClient(...)` in a constructor + `this._client.method()` → CALLS to the class method that the factory creates/imports (confidence 0.80); the field is looked up within the file. `React.Component` / member / qualified — skip. `tsconfig.app.json` without `extends` from `tsconfig.json` — skip. Dynamic `import()` — skip. `require()` with a non-literal (`require(name)`, template `${}`) — skip. `this.<field>` is not resolved if the field is assigned by something other than a call (an object literal, a parameter), and does not distinguish identical field names in different classes of one file.

**tsc / language service:** not needed after #8–#10 (unique method CALLS, tsconfig `paths`, bare IMPORTS `pkg:name`). Fixtures and goldens are closed without tsc. Optional backlog for **v0.4**, if unique-name turns out to be insufficient on a live repo.

---

## Data — PostgreSQL

### sql-migrations (v0.2, P0)

**Nodes:** SqlTable, SqlColumn, Migration (file)

**Sources:** `migrations/*.sql`, `CREATE TABLE`, `ALTER TABLE`.

**Edges:** DEFINES (migration → table), CONTAINS (table → column)

**Confidence:** 0.95+ for static SQL in migration files.

---

### pg-queries (v0.2, P0)

**Nodes:** the Function → SqlTable/Column relation

**Edges:** READS, WRITES

**Sources:**
- Node: `pool.query('SELECT ... FROM users')`, `client.query(...)`
- Rust: `query("…")` / `.query("…")` / `.prepare_typed("…")` / `.prepare` / `.query_opt` / `.execute` / `.batch_execute` with a string literal of SQL (not `sqlx::query!` — v0.4+). Methods in an `impl` are resolved by unique `Type.method`.
- SQL string literals in `.ts` / `.js` / `.rs`

**Confidence:** 0.7–0.9 (parsing SQL strings is a heuristic)

**Does not see:** SQL through `$queryRaw` without a literal; a query builder without a literal. Sequelize — [V0.4.md](V0.4.md) #5. Prisma — the `prisma` extractor. TypeORM — the `typeorm` extractor.

---

## Data — MongoDB

### mongodb-queries (v0.2, P0; mongoose v0.6)

**Nodes:** `collection:name` (we do not emit MongoField)

**Edges:** READS, WRITES (with a seed `fn`, including `Class.method`)

**Sources:**
- native driver: a `db.collection('users')` literal; `.find` / `findOne` / `aggregate` → READS; `insertOne` / `insertMany` / `updateOne` / `deleteOne` / `replaceOne` → WRITES
- mongoose: `mongoose.model('User', schema)` / `model('User', schema)` → `collection:` from an explicit `{ collection: 'users' }` on the Schema (the second argument of `new Schema`, a string literal) **or** from the model name **as is** (no pluralize, unlike Sequelize)
- a `new Schema(..., { collection: 'orders' })` / `new mongoose.Schema(...)` literal → `collection:orders`
- `User.find()` / `findOne` / `insertOne` / `create` and the same method set as native, on a **unique** model ident bound in the same file (`const User = mongoose.model(...)`)
- `this._model.find(...)` / `this._model.create(...)` in a class where the model is known from the constructor: `super('Order', ctx)` (a literal), `super(Order.modelName)` or `this._model = Order` — including a `Model` without the `Model` suffix (`AudienceViewStatisticsModel` → `AudienceViewStatistics`)
- **model factory (v0.9.1):** `createModelWithPlugins('Operation', schema)` (the function name contains `model`) → `collection:` from the schema; `Base.discriminator('Launch', schema)` inherits the base model's collection; `export const Alias = Model` / a re-export under another name inherits the collection (alias chains are expanded)

**Confidence:** READS 0.80, WRITES 0.85 for a literal.

**Does not see:** `db.collection(name)` / `collection(process.env.X)` / a template with `${}`; an ident model name `mongoose.model(name)`; an ambiguous ident (two models with one name and different collections); `User.find()` if the model is not bound in the file; `this._model` in a base class if the collection is known only in a subclass (the base method code is not duplicated per subclass); an aggregation pipeline without a collection name.

---

## Frameworks — backend HTTP

### axum-routes (v0.2, P1)

**Nodes:** HttpRoute `{ method, path }` — id `route:METHOD path`

**Edges:** HANDLES (route → handler function)

**Sources:**
- `.route("/api/users", post(create_user))`
- `.route("/api/users/{id}", get(get_user))`
- method: `get` / `post` / `put` / `delete` / `patch` or `axum::routing::post`
- handler: an identifier or a `scoped_identifier` (`handlers::create_user`)

**Confidence:** 0.85+ (implementation 0.90) for a string path literal + handler resolution to a seed `fn:*`

**Does not see:** a non-literal path; `.nest("/api", subrouter)`; middleware; a MethodRouter without `.route`.

Lives in `ctxspan-extract-rust` (`AxumRoutesExtractor`), after rust-core.

### express-routes (v0.3, P0)

**Nodes:** HttpRoute `{ method, path }`

**Edges:** HANDLES (route → handler function)

**Sources:**
- `app.get('/users', getUsers)`, `router.post('/users', createUser)`
- `router.route('/users').get(handler)` — the path from `.route(literal)`
- middleware: the last handler after the path (`router.get('/users/:id', auth, getUser)`; `wrapper(UserController.getRoles)` / `UserController.getRoles`)
- inline handler: the final `(req, res) => {}` / `async (req, res) => {}` / `function (req, res) {}` gets a synthetic `fn:file#METHOD /path` (the path before mounting, line the start of the function), `HANDLES` goes to it rather than to the first middleware; CALLS from the body of such a handler is extracted by the TS extractor (`routes.rs`) with the same id, so `callees` works
- mount: `app.use('/prefix', router)` / `router.use('/prefix', child)` — a path literal + identifier; a Router from `Router()` / `express.Router()` and `export default`, as well as TS `export const router = Router()`; a default import, a named import `{router as child}`, a namespace `import * as ns` and `const {router: child} = require('./mod')` (`./` / `../`, including `index.ts`); prefixes transitively
- `route_to_data` hides `HANDLES` from `*.spec.*`/`tests/` if the same `route:` has a production handler
- `router.all('/x', handler)` → `route:ALL /x` (v0.10.3; the dmp-backend enclave permission probe was invisible)
- **The route is a contract (v0.10.3):** an unresolved handler no longer hides the endpoint. A factory handler (`getScriptArchive(TYPES.VCS)`), an unknown controller method or a missing seed still emits the `route:` node, just without `HANDLES`; coverage reports it as `no_handler`. Before, the whole endpoint disappeared (5 routes of dmp-backend and 3 of pipeline-manager were missing for this reason).
- **Handlers through imports (v0.10.3):** a named import resolves through the import target, not through a global name — two modules exporting `downloadLog` used to make the route vanish (`route:GET /pipeline/jobs/:id/ddm-session-logs`), now the import decides. `controller.method` resolves through a default or named import of the object; `export const controller = { async method() {} }` / `module.exports = { async method() {} }` now produce `fn:file#controller.method` / `fn:file#method` (the TS extractor used to skip object shorthand methods, so adsplatform/segment/system-settings handlers had no `fn` to point at).

**Confidence:** 0.85+ (implementation 0.90) for a string path literal (starts with `/`) + a named function in the seed `fn:*`

**Does not see:** `app.use(dynamicRouter)`, a path from a variable, `app.use(fn)` without a path, re-exporting a Router; a handler produced by a factory call or an array of middleware is now emitted as a route **without** `HANDLES` (the endpoint is visible, the handler is not); CALLS from an inline handler are lost if the registration sits inside a `function` declaration (the TS extractor does not create a node for a nested inline handler).

Lives in `ctxspan-extract-express` (`ExpressRoutesExtractor`), after typescript-core (a seed fn is needed).

---

### nestjs-routes (v0.3, P0)

**Nodes:** HttpRoute `{ method, path }` (path = controller prefix + method path)

**Edges:** HANDLES (route → controller method)

**Sources:**
- `@Controller('users')` + `@Get()`, `@Post(':id')`
- same-file `const PATH = '/foo'` and a template from literals / a same-file const (`` `${prefix}/x` ``, `` `/static` ``)
- a unique `enum ApiPath { Webhooks = 'webhooks' }` / `const ApiPath = { Webhooks: 'webhooks' }` **in indexed files** → `` `${ApiPath.Webhooks}/google` `` (without tsc / `node_modules`)
- a global prefix: `setGlobalPrefix('api')` or same-file `const p = 'api'; setGlobalPrefix(p)`

**Confidence:** 0.9+ (implementation 0.90) for static decorators; handler seed `fn:file#Class.method`

**Does not see:** `setGlobalPrefix` from another file / a member (`config.api`) / `process.env`; a path in `@Controller`/`@Get`/`@Post` — a bare ident from an import without a unique enum/object in the tree; an ambiguous `ApiPath.x` (two different literals); a package only in `node_modules` / `dist` — **skip**, without a false `route:METHOD /` ([OQ-23](OPEN_QUESTIONS.md#oq-23-nest-controller--get--post--path-is-not-a-string-literal--v032-24)); dynamic module registration without an AST pattern; `@Query` / `@Mutation` / `@Resolver` (the graphql extractor).

**A comment is not a member boundary (v0.10.3).** `@Post('/pipelines')` … `// @TODO` … `@ApiOkResponse()` … `method()` is one decorator stack. The extractor used to clear the pending decorators on the `comment` node, which silently dropped every route whose swagger decorators were interleaved with a comment (`pipeline-manager`: 11/14 routes, three POSTs missing). Comments are now skipped like whitespace.

Lives in `ctxspan-extract-nestjs` (`NestJsRoutesExtractor`), after typescript-core and express-routes.

---

## GraphQL

### graphql (v0.3, P0)

**Nodes:** GraphQLOperation (`gql:Query.users`, `gql:Mutation.createUser`, `gql:Subscription.userAdded`), GraphQLType (`gql_type:User`)

**Edges:**
- RESOLVES (operation → resolver fn)
- DEFINES (schema file → type/operation)
- READS / WRITES (resolver fn → PG column / Mongo collection — via pg-queries / mongodb-queries)

**Sources:**
- `.graphql` / `.gql` schema files — a heuristic: `type User` → `gql_type:User`; fields in `type Query` / `type Mutation` / `type Subscription` → `gql:Query.name`
- NestJS code-first: `@Query()`, `@Mutation()`, `@Subscription()` on a class method → `gql` + RESOLVES to the seed `fn:file#Class.method` (the method name; a string first argument overrides)
- Apollo Server: `resolvers: { Query: { users: listUsers } }` / `const resolvers = …` — an identifier → a unique seed `fn` (0.90); arrow / spread / a type map (`User:`) — skip
- **graphql-js object schema (v0.9):** `new GraphQLObjectType({ name: 'Query' | 'Mutation' | 'Subscription', fields: { ... } })`, including `fields: () => ({...})` and spread `...require('./queries/x')` / `...require('./x').default`. Fields from an exported object (`module.exports = { field: { resolve() {} } }` / `export default {...}`): `field: { resolve() {} }` and `field: { resolve: () => {} }` → `fn:file#field.resolve`; `field: () => {}` → `fn:file#field`; `resolve: namedFn` → a unique seed `fn`. **Shorthand export (v0.9.1):** `const accessRequestCreate = { async resolve() {} }; module.exports = { accessRequestCreate }` → `RESOLVES` to `fn:file#accessRequestCreate.resolve`. **Resolver factory (v0.9.3):** `resolve: buildOrgRolesResolver({...})` / `getChildrenByFilteredParentQuery({...})` → `RESOLVES` to the factory function (its closure CALLS are already attributed to it); a local `const X = {...}` is expanded on shorthand export, so `resolve` inside `X` is visible. **Mixin scope wrapper (v0.9.4):** `const queries = queryMixin({..., commonResolve: (parent, args, ctx) => {}})` + `module.exports = { activityLog: queries.activityLog }` → `RESOLVES` to `fn:file#commonResolve`, because the mixin assigns `resolve: commonResolve` to the wrapper field. From `queryMixin(...)` / `mutationsMixin(...)` the root is the namespace; its generated picks, explicit `extensions` and `...require` / local `...ident` spread fields become nested children (v0.10.2, next paragraph). `*.spec.*` / `tests/` do not produce gql nodes.

**Root operations, not flattened namespaces (v0.10.1, P-37, [ADR-034](KNOWLEDGE_BASE.md#adr-034-graphql-gql-nodes-are-root-operations-nested-resolvers-are-attached-not-promoted-p-37)).** A namespaced schema — `queryMixin(...)` / `mutationsMixin(...)`, or `new GraphQLObjectType({ name: 'Query', fields: {...} })`, possibly behind a barrel (`module.exports = require('./dict')`, `export * from './query'`) — produces exactly **one root** `gql:Query.<namespace>`; the explicit `extensions` resolvers attach to that root with `RESOLVES` (0.90) and are **not** roots. The namespace name is the first of: `scope` (queryMixin only; the inner type level stays nested), `customTypeName`, an inline `new *ObjectType({ name })`, the first string literal of an inline factory call, an identifier → `type_names` in the same file, an identifier → import → `new *ObjectType({ name })` / default-export delegation / barrels (`export *`, named, `module.exports = require`; visited set, depth ≤ 3), and last an identifier → import → `DefaultExport::TypeName(N)` where `N` is the first string literal of the exported factory call **and the factory is provably a type factory** (T6′: on dmp-backend the delegated `mongooseModelToGraphQLType('Order', OrderType, …)` → `Query.order`). **Computed keys:** `[SUBSCRIPTIONS.JOB]: job` resolves the enum member from a same-file or imported `const`/`enum` → `gql:Subscription.job`. **Subscriptions:** the root is mandatory; a named `subscribe` filter attaches with `RESOLVES` at 0.70, and an event-driven subscription legitimately has no `READS`, so `route_to_data` reports `no_data` — that is not a graph hole. Names are decapitalized the way the schemas do it (every `\w` run start → lowercase: `MetadataAggregatorColumn` → `metadataAggregatorColumn`). **If the namespace name cannot be proven** (T1–T6′ all fail, e.g. `module.exports = makeType(model)`) the module emits **nothing** — no root node, no promoted extensions: false negative over false positive.

**Nested operation fields (v0.10.2, P-38, [ADR-035](KNOWLEDGE_BASE.md#adr-035-field-level-gql-nodes-under-a-root--p-38-generated-crud--collection)).** The root keeps its aggregate `RESOLVES`; the fields the mixin actually builds become children: the generated picks (`pickedQueries` literal ∩ `{get, list, getDistinctByRegex}`, absent → `get, list`; `pickedMutations` ∩ `{create, replace, createOrReplace, createOrMerge, merge, remove}`, absent → all six), explicit `extensions` in source order, and a `...require('./x')` / local `...obj` spread expanded from the target module's shape (barrels followed). One node per name: a name that is both generated and extended keeps the generated position but the extension resolver wins (the schema assembly does the same). A literal `namespace` (`mutationsMixin`) or `scope` (`queryMixin`) adds one container level: `gql:Mutation.audienceQuery.advertiser.create`, `gql:Query.mda.metadataAggregatorInstance.get`; a non-literal one emits no container. Each child gets `CONTAINS` from its parent (0.90), `DEFINES` from its own declaring file (0.85, a spread field points at the target module) and its precise `RESOLVES` (0.90 / 0.70). Picks that are not a literal array (identifier/call/spread) emit no generated children — only extensions. Return-type fields (`Job.id`, `JobsList.totalCount`) are never promoted. Root ids/edges are byte-identical to v0.10.1 and the frontend extractor still emits 2-segment ids, so client↔backend matching is untouched.

**P-38 — generated CRUD → collection.** A generated child gets a direct `READS`/`WRITES` to the service's `collection:<Model>` when the type is provably bound to one: `service: <Ident>` → a class whose constructor has `super('<Lit>')` (0.85), `super(<Model>.modelName)` resolved to a model module literal (0.75), or `this._model = mongoose.model('<Lit>')` (0.85); a guarded factory type whose second argument is imported under the proved type's name (0.85) or resolves to a model module literal (0.80). Otherwise **no data edge**: the leaf stays `no_data`, which is the truth, and no `collection:` node is invented (it belongs to the Mongo extractor). A generated child also gets `RESOLVES` to the service method **only when that class declares it** (0.85); inherited `CrudService.create/get/...` gets none. `explain` phrases the gql→collection edge as "the operation reads/writes this collection".

**Confidence:** 0.90 for Nest `@Query`/`@Mutation`/`@Subscription`, an Apollo identifier and a graphql-js resolver; 0.85 for DEFINES from `.graphql` / `.gql` and a graphql-js object schema; 0.70 for a subscription `subscribe` filter; 0.90 `CONTAINS` parent → nested child; 0.85 `DEFINES` nested child; 0.85/0.75/0.80 for P-38 `READS`/`WRITES` (service literal / model name / factory literal); 0.85 for `RESOLVES` to a declared service method.

**Does not see:** a schema assembled only at runtime; stitched schemas; Apollo arrow/anonymous; `@Get`/`@Post` (that is nestjs-routes); dynamic field names; a schema assembled from SDL strings in JS. A type built by a factory whose name is not provably its first parameter (`module.exports = makeType(model)` → the namespace is not emitted, so its fields never become roots); a barrel cycle deeper than the visited-set guard; a computed key that is not a resolvable enum/const member; a `subscribe` filter that is not a named fn (an inline arrow inside a mixin); event payload columns for a subscription (no static `READS` → `no_data`); the alias text itself. Nested: a non-literal pick set, `namespace`/`scope`, more than one container level, an imported `...object` spread (only a local object literal is expanded), a generated name whose model cannot be proven (no `READS`/`WRITES`; the node and `no_data` stay), an inherited CRUD method (no `RESOLVES`), and a generated-name convention that the helper does not actually create (the intersection keeps only the six mutation names and the three query names).

Lives in `ctxspan-extract-graphql` (`GraphqlExtractor`), after nestjs-routes. Needs a seed fn (typescript-core) and discovery of `.graphql`/`.gql`.

---

## Frameworks — frontend

### react-components (v0.3, P0)

**Nodes:** `component:file#Name`, `hook:file#useXxx` (custom)

**Edges:**
- DEFINES (`file:*` → component / hook)
- RENDERS (parent JSX → child component)
- USES_HOOK (component → custom hook)

**Sources:** tree-sitter TSX/JSX (components); `.ts`/`.js` too, for hooks.

**Confidence:**
- an explicit `<UserCard />` — 0.85
- `{condition && <UserCard />}` / ternary — 0.70
- USES_HOOK custom `useXxx()` — 0.85
- `component={UserCard}` (PascalCase identifier) — 0.85
- `React.lazy(() => import('./UserCard'))` / `lazy(...)` from `'react'`, if the binding is used as a JSX tag or `component={Card}` — 0.85

**Does not see:** an HOC without a JSX tag and without `component={Ident}`; render props without a JSX tag; `component={userCard}` / `component="UserCard"` / html tags (`div`); `React.lazy(() => import('./missing'))` without a component in the module; built-in `useState` / `useEffect` / …; a JSX name from `import … from 'pkg'` (we do not emit unique-name to someone else's `component:#Name` in a monorepo).

Lives in `ctxspan-extract-react` (`ReactComponentsExtractor`), after graphql. A component is PascalCase + JSX (a class — `extends Component`); a hook is `use` + a capital letter. RENDERS resolution: same-file, otherwise a relative import, otherwise a unique name; an npm package — skip.

---

### http-client (v0.3, P0)

**Nodes:** a unique `export const NameDocument = gql`…`` in indexed files → `gql:Query.field` / Mutation / Subscription (as a tagged helper). Otherwise only edges to a seed `route:*` / `gql:*`. Since P-09 an unresolved literal call creates `http_call:METHOD path` (P-09 workspace link) — only if the seed has no matching `route:`; a resolved call gets no twin node.

**Edges:** CALLS (fn or `component` → route / gql operation / `http_call`)

**Sources:**
- `fetch('/api/users')`, `fetch('/api/users', { method: 'POST' })`
- `axios.get/post/put/delete/patch('/api/users')`
- an identifier `{ url, method }` (orval `apiClient({ url, method })`; method default GET)
- a static template `` `/api/x` `` (without `${}`)
- 1–5 hop: an identifier call to a unique `getX` / `useGetX` that already CALLS a `route`/`gql` → CALLS with the caller (`component` / `hook` / `fn`), confidence 0.65
- a `gql`/`graphql` tagged template and `useQuery`/`useMutation`/`useSubscription`/`useLazyQuery`/`useSuspenseQuery`/`graphql` HOC (inline or a same-file const) → `gql:Query.field` by the first field in `{ … }`
- unique-name `useQuery(UsersDocument)` and the same hooks: `export const UsersDocument = gql`…`` in another indexed file (a codegen `.documents.ts` in the repo), like `ApiPath.x` / `KafkaTopics.x`
- a unique `export { default as NAME } from './x.graphql'` / `import NAME from './x.graphql'` — the operation from the file (the first field `query`/`mutation`/`subscription`) → `useQuery(NAME)` / `graphql(NAME)`

**Confidence:** 0.70 if the path literal matched an existing `route` or a `gql` operation name; 0.65 for the hop `useGetX` → route. Unresolved `http_call`: 0.70 with an explicit `method`, 0.65 with the default GET.

**Does not see:** templated URLs with interpolation (`fetch(\`${base}${path}\`)`); `gql` with `${fragment}` / without an operation; two different templates for one `*Document` name (ambiguous); an ident without a unique export (`useQuery(MissingDocument)`). `generated/` is not in the default ignore — if codegen writes there, add a glob to `ignore`; `**/node_modules/` is already ignored. OpenAPI **without** generated files — spike v0.5 #8, no crate.

Lives in `ctxspan-extract-ts` (`HttpClientExtractor`), **after** react-components in the pipeline (the `route` / `gql` / `component` / `hook` seeds are needed). `fetch(literal or static template)` — GET if there is no `{ method: 'POST' }`; `axios.get/post/…`; an identifier `{ url, method }` (method default GET); exact path match; the caller is `component:file#Name`, otherwise `hook:`, otherwise `fn:`. Fullstack-slice precision (#21): RENDERS **100%** (1 TP, 0 FP on `div`), URL-matching **100%** (1 TP `fetch POST /api/users`, 0 FP on other route/gql).

---

## Configuration

### env-vars (v0.2, P1)

**Nodes:** EnvVar

**Edges:** READS (code → env), DOCUMENTS (`.env.example` → env)

**Sources:**
- `process.env.X` / `process.env['X']` (TS/JS) — a literal **name**; the enclosing `fn`, a class method `fn:file#Class.method`, otherwise the `mod:` / `file:` from the seed
- `std::env::var("X")` / `env::var("X")` (Rust) — a literal **name**
- only the basename **`.env.example`** (keys; the right side of `KEY=value` is discarded)
- **node-config (v0.9):** `config/custom-environment-variables.json` (`{"clickhouse": {"host": "CLICKHOUSE_HOST"}}`, including `{"__name": "…"}`) + `config.get('clickhouse.host')` → READS `env:CLICKHOUSE_HOST`; `config.get('clickhouse')` (a parent path) pulls in nested mappings if there are ≤ 10; `require('config')` and `import config from 'config'` are treated as the same object

**Does not index:** `.env`, `.env.local`, `.env.production`, runtime `std::env::var`, `process.env[var]`. A constructor / class field — no fallback to the module. The graph has no value field — only `env:NAME`. node-config: `config.has` / `config.util` / `config.get` with an ident or a template `${}`; a mapping outside `custom-environment-variables.json` (`default.json` + `NODE_CONFIG`); fan-out > 10 env vars on one parent path.

**Confidence:** 0.9+ for a direct var name in code.

---

## v0.4 — sequelize and kafkajs ([V0.4.md](V0.4.md))

### sequelize

**What:** `@Table({ tableName: 'users' })` / `@Table('users')` / `sequelize.define(..., { tableName })` / `Model.init(..., { tableName })` → `table:public.users`. `User.findAll` / `create` and `this.userModel.findAll` (`FooModel` → the class `Foo` or `FooEntity`). `@InjectModel(Class)` on a constructor param / class field → `this.prop.findAll` without the `Model` suffix. READS/WRITES with a seed fn (`Class.method`).

**Does not see:** a class name without `tableName` (no pluralize); an ident / a template with `${}`; ORM columns; `InjectModel(models.User)` (not an identifier).

**Confidence:** READS 0.80, WRITES 0.85.

### kafkajs

**What:** `send({ topic: 'user.created' })` → PUBLISHES; `subscribe({ topic })` / `subscribe({ topics: ['a','b'] })` → CONSUMES; Nest `kafkaClient.emit('user.created', …)` → PUBLISHES; `@EventPattern('user.created')` → CONSUMES. A static template without `${}` — yes. A unique `enum` / const object `KafkaTopics.x` in the index — like nestjs `ApiPath.x`.

**Does not see:** a bare ident topic; an ambiguous `Type.member`; an env prefix / `${}`; `emitter.emit` without `kafka` in the object name.

**Confidence:** 0.80.

## v0.4.1 — Lola leftovers ([V0.4.1.md](V0.4.1.md))

Unique `KafkaTopics.x`; `@InjectModel(Class)` without the `Model` suffix.

## v0.5 — Prisma / Next / … ([V0.5.md](V0.5.md))

### prisma

**What:** `schema.prisma` `model` → `table:` / `column:` + CONTAINS. `prisma.user.findMany` / `create` (and `this.prisma.user`) → READS/WRITES with a seed fn. A unique camelCase delegate from the model name. Field-level: `select` / `include` / `where` / `orderBy` / `data` / `create` / `update` / `upsert` → READS/WRITES on `column:` taking `@map` and a nested relation-`select` into account; `AND`/`OR`/`NOT`, `some/every/none/is/isNot` recursively.

**Does not see:** `$queryRaw` / `$executeRaw` (pg-queries, if there is an SQL literal); relation fields; an ident `@@map`; pluralize without `@@map`; the generated client in `node_modules`. Field-level: `select`/`data`/`where` given by a variable or a call; spread (`...dto`), computed (`{ [key]: 1 }`), `undefined`; `findMany()` without `select` (no columns — a row is read, not a field); aggregate `_count`/`_sum`/`_avg`/`_min`/`_max`; `$transaction`.

**Confidence:** CONTAINS 0.95, READS 0.80, WRITES 0.85; field READS 0.85 (projection) / 0.75 (filter, nested relation-select); field WRITES 0.85.

**Column coverage:** `coverage` has no hole counter for `column:` (core `coverage_holes` looks at route/table/ch_table/collection/gql). An untouched column is visible as `blast-radius column:…` → `status: unlinked` + `partial: true`; see [GAPS.md](GAPS.md) §3.

### typeorm

**What:** `@Entity('users')` / `{ name }` / `{ tableName }` → `table:` / `@Column` → `column:` + CONTAINS. `getRepository(User).find()`, `User.find()`, `@InjectRepository(User)` + `this.users.find()` / `save` → READS/WRITES with a seed fn. Without a name — the class name, no pluralize. Field-level: `select` / `where` / `order` / `findOneBy` / `save` / `insert` / `update` / `upsert` / `increment` → READS/WRITES on `column:` by the `@Column` name (`{ name }` is taken into account).

**Does not see:** an ident `name`; relation fields without a column decorator; `query()` raw SQL (pg-queries, if a literal); `createQueryBuilder`. Field-level: `select`/`where` in a variable or a call, spread/computed keys, a nested relation-`select`, `insert`/`upsert` without a literal object, a dotted path `increment`/`decrement` (`'profile.views'`).

**Confidence:** CONTAINS 0.95, READS 0.80, WRITES 0.85; field READS 0.85 (projection) / 0.75 (filter); field WRITES 0.85.

### nextjs

**What:** App Router `app/**/route.ts` export `GET`/`POST`/… and `page.tsx` default → `route:METHOD path` + HANDLES. Pages `pages/api/*.ts` default → `GET path`. `[id]` → `:id`; route groups `(shop)` are not in the URL.

**Does not see:** `layout.tsx` / `_lib` / intercepting `(.)`; a Pages API method other than GET; `middleware.ts`; React RENDERS (already `react-components`).

**Confidence:** HANDLES 0.90.

### rabbitmq

**What:** amqplib `assertExchange` / `assertQueue` / `bindQueue` → `exchange:` / `queue:` / `binding:`; BINDS exchange→queue. `publish` PUBLISHES→exchange; `sendToQueue` PUBLISHES→queue; `consume` CONSUMES→queue. Unique `Type.member`.

**Does not see:** an ident / `${}`; Nest `ClientProxy.emit` without amqplib; definitions JSON / docker-compose.

**Confidence:** PUBLISHES/CONSUMES 0.80; BINDS 0.90.

### clickhouse

**What:** `.sql` `CREATE TABLE … ENGINE = *MergeTree*` → `ch_table:` / `ch_column:` + CONTAINS; `CREATE MATERIALIZED VIEW` → `ch_mv:` + READS of the source. `@clickhouse/client` `insert({ table })` WRITES; `this.member.query`/`command`/`exec`({ query }) READS/WRITES; `command` `{ query: CREATE TABLE … MergeTree }` literal → `ch_table`/`ch_column` like `.sql`. `.rs` with `clickhouse::` / `use clickhouse` / `MergeTree`: `client.query("SELECT … FROM db.t")` READS/WRITES; DDL MergeTree in a string. A DB without a qualifier — `default`. Unique `Type.member`.

**Does not see:** PostgreSQL `CREATE TABLE` without ENGINE; `pool.query('SELECT')` in a file without the clickhouse crate (pg-queries); an ident / `${}`. sql-migrations does not emit MergeTree as `table:`. Go ClickHouse — out of scope.

**Confidence:** CONTAINS 0.95, READS 0.80, WRITES 0.85.

### redux (v0.8)

**What:** `createSlice({ name: 'counter' })` / literal `combineReducers` keys / `configureStore({ reducer })` → `slice:counter`. `useSelector((state) => state.counter…)` → READS `slice:counter` with the enclosing `fn`/`component`.

**Does not see:** an ident / computed `state[name]`; a `connect()` mapState without `useSelector`.

**Confidence:** READS 0.80.

### fastify

**What:** `fastify.get/post/put/delete/patch` with a path literal + a final identifier → `route:` + HANDLES. `route({ method, url, handler })`. `register(plugin, { prefix: '/api' })` join. A same-file named plugin.

**Express files are skipped:** if a file imports Express (`from 'express'`, `require('express')`, `from 'express/...'`), the Fastify extractor does not parse it. Otherwise the common `router.post(...)` syntax produced a second, unprefixed `route:POST /` and an extra `HANDLES` (dmp-backend webhooks, v0.9.2).

**Does not see:** an ident path; an anonymous handler; `fastify.all`; a prefix from another file / env.

**Confidence:** HANDLES 0.90.

The code of the other extractors — only per checklist item.

### `ctxspan explain` without edges

`ctxspan explain` without edges lists the extractors by node kind (the kind map is in `crates/ctxspan-core/src/explain.rs`); this is a map of kinds, not proof that this particular extractor parsed the file. `doc: null` means the extractor has no documented blind spots.

| Extractor | Why v0.5 |
|-----------|----------|
| **tsc / language service** | not needed after #8–#10; optional if unique-name is insufficient on a live repo |
| **fastify-routes** | ✅ v0.5 #7 |
| **prisma-schema** | ✅ v0.5 #2 |
| **typeorm-entities** | ✅ v0.5 #3 |
| **nextjs-routes** | ✅ v0.5 #4 |
| **rabbitmq** | ✅ v0.5 #5 |
| **clickhouse-schema** | ✅ v0.5 #6 |
| **openapi** | ✅ spike v0.5 #8 without a crate (ADR-027) |
| **docker-compose** | Infra, not core |

---

## v0.10.1 — product review fixes (dmp-frontend / dmp-backend)

Behavior changes the agent sees (details and numbers — [PRODUCT_REVIEW_2026-12-05.md](PRODUCT_REVIEW_2026-12-05.md) §7):

- **typescript-core** — a synthetic `fn:<file>#default` for `module.exports = () => {}` / `export default () => {}`; CALLS from an inline `app.use(async (req,res,next) => { fn(...) })`; `ApolloReactHooks.useMutation(Document)` / namespaced hooks are linked to `gql:`; a `gql:` node gets the operation name (`mutation MakeOrder` → `name: "MakeOrder"`), the id stays `Type.rootField`; if several documents share a root field, each operation gets `gql_op:<Name>` + `ALIASES → gql:`; `gql_type` — only top-level `type X {` (client document fields no longer create types).
- **express-routes** — `const app = express()`, `new express.Router()`, `app.use(fn)` / `use(fn())` / inline arrow, a bare `X.use(router)` as mount, `router.use('/path', require('./x'))`, `module.exports = router`; the middleware registration order is **not** modeled (route → middleware CALLS is an upper bound, marked in `impact.summary.blind_spots`).
- **graphql** — `new serviceType(context)` + `service[methodName]` from mixins (`queryMixin`/`mutationsMixin`) resolve to a concrete service method; `serviceType`/`methodName` in factories (`getChildrenByFilteredParentQuery`); `gql_type` without false fields.
- **mongodb-queries** — `this._model`/`this._makeQuery` in `CrudService` subclasses, inherited CRUD (`get/getOne/getMany/getById/list/count/distinct/aggregate/create/…`) gives READS/WRITES on the subclass collection; Mongoose fields → `mongo_field:<collection>.<field>` + CONTAINS; field-level READS/WRITES from `find/findOne/count/delete*/update*/insert*/replace*` (including `$set`).
- **react-components** — router config (`{path, component}`, a `RouteNames` map), lazy wrappers `import()`, barrel `export { default } from`; `route:UI <path>` (`kind: ui_route`) + RENDERS.
- **nextjs** — the extractor runs only if `package.json` has `next` or a `next.config.*` exists.
- **coverage / blast_radius / route_to_data** — test paths are excluded by default (`test_holes_excluded`, `test_nodes_hidden`); client gql documents — `client_operations`, not holes; a `HANDLES`/`RESOLVES` hop (and `ALIASES` for `gql_op`) does not consume `--depth`; `unlinked_kind: external` — the chain ended at a client of another service / ClickHouse / blockchain / outbox, rather than losing an edge.

---

## Implementation priority

| Order | Extractor | Version |
|---------|-----------|--------|
| 1 | rust-core | v0.1 |
| 2 | typescript-core | v0.2 |
| 3 | sql-migrations | v0.2 |
| 4 | pg-queries | v0.2 |
| 5 | mongodb-queries | v0.2 |
| 6 | env-vars | v0.2 |
| 7 | axum-routes | v0.2 |
| 8 | express-routes | v0.3 |
| 9 | nestjs-routes | v0.3 |
| 10 | graphql | v0.3 |
| 11 | react-components | v0.3 |
| 12 | http-client | v0.3 |
| 13 | sequelize | v0.4 |
| 14 | kafkajs | v0.4 |
| 15 | prisma | v0.5 |
| 16 | typeorm | v0.5 |
| 17 | nextjs | v0.5 |
| 18 | rabbitmq | v0.5 |
| 19 | clickhouse | v0.5 |
| 20 | fastify | v0.5 |
| 21 | redux | v0.8 |

---

## Registry and adding an extractor (P-16)

The single registration point is `crates/ctxspan/src/registry.rs`:

- `ENTRIES: &'static [ExtractorEntry]`; **the array order = the run order**;
- an entry: `name` (== `Extractor::name()`), `description`, `since`, `phase`, `needs`, `options`, `factory`;
- `factory` — `fn() -> &'static dyn Extractor` via `shim!` over a unit struct;
- `cli.rs` does not import extractor crates (the test `cli_module_has_no_extractor_imports`).

Checklist for a new built-in extractor:

1. `crates/ctxspan-extract-<name>/` + a member in the root `Cargo.toml`.
2. `impl Extractor`; a unit struct (`#[derive(Debug, Default, Clone, Copy)]`).
3. A dependency in `crates/ctxspan/Cargo.toml` — only for the sake of `registry.rs`.
4. One entry in `ENTRIES` + `shim!`.
5. The position in the array is the run position (before/after dependents; otherwise at the end of the phase).
6. Unit tests in the crate + E2E in `crates/ctxspan/tests/`; a golden JSON — if nodes/edges were added.
7. `docs/EXTRACTORS.md` (what/sources/edges/does not see/confidence); options — in `OptionSpec.doc`.
8. `cargo test --workspace` + `ctxspan index .`.

`extractors.enable/disable/options` in yaml, CLI `--extractors`/`--no-extractor`,
`ctxspan extractors list [--json] [--all]` and `doctor` — see [CONFIG.md](CONFIG.md).

---

## Open questions about extractors

| ID | Question | Comment |
|----|--------|-------------|
| E-1 | One extractor per crate or grouping? | Lean: a separate crate per extractor |
| E-2 | Versioning rules (`rule_version`) | Yes — for CI and regression |
| E-3 | NestJS GraphQL code-first vs schema-first | Both patterns in v0.3, decorators take priority |
| E-4 | mongoose vs native driver in mongodb-queries | Both; a shared `collection:name` node; mongoose v0.6 (no pluralize) |
