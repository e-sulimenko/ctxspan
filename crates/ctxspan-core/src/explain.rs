use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde::Serialize;

use crate::query::{
  edge_ref, node_ref, resolve_symbol, symbol_response, unlinked_reason, EdgeRef, NodeRef,
  ResolveResult, SymbolResponse, BLAST_RADIUS_ADVISORY, UNLINKED_NO_HANDLER, UNLINKED_NO_RESOLVER,
};
use crate::store::{EdgeDirection, GraphStore};

/// One static fact about an edge. `why` is a fixed phrase for the edge kind,
/// not a claim about runtime.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ExplainEdge {
  #[serde(flatten)]
  pub edge: EdgeRef,
  /// Why this edge exists. Static table by `edge_kind`.
  pub why: String,
}

/// One extractor that produced the node's edges (or that usually creates this node kind).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ExtractorNote {
  pub name: String,
  /// `edges` — the extractor is visible in the provenance of an incident edge.
  /// `node_kind` — no edges, the extractor is inferred from the node kind.
  pub basis: String,
  pub edges: usize,
  /// Section of docs/EXTRACTORS.md. `null` means no documented blind spots.
  pub doc: Option<String>,
  /// Verbatim lines from `doc`. Never generated.
  pub limitations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ExplainResponse {
  #[serde(flatten)]
  pub symbol: SymbolResponse,
  /// `None` only for `not_found` / `ambiguous`.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub node: Option<NodeRef>,
  /// The DEFINES edge (file/mod → node), kept out of `incoming`.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub defined_by: Option<EdgeRef>,
  pub incoming: Vec<ExplainEdge>,
  pub outgoing: Vec<ExplainEdge>,
  /// Edges before the per-direction `limit`.
  pub incoming_total: usize,
  pub outgoing_total: usize,
  /// `(incoming_total - incoming.len()) + (outgoing_total - outgoing.len())`.
  pub omitted_by_limit: usize,
  pub extractors: Vec<ExtractorNote>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub unlinked: Option<String>,
  /// Only `no_handler` / `no_resolver` — the same vocabulary as `route_to_data`.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub unlinked_kind: Option<String>,
  pub advisory: String,
}

const NO_EDGES_NEXT: &str = "The symbol exists, but no static edges were extracted. That is not proof that source-level relations do not exist. Use references, find, or stats.";

const ROUTE_TO_DATA_NEXT: &str =
  "`route_to_data` follows handler → data; explain shows one hop only.";

/// Fixed `why` per edge kind. A new edge kind must be added here (unit test).
const WHY: &[(&str, &str)] = &[
  ("CALLS", "a static call site targets this node"),
  ("IMPORTS", "an import statement resolves to this node"),
  (
    "READS",
    "a static read site touches this node (SQL, ORM, selector, env)",
  ),
  ("WRITES", "a static SQL/ORM site writes this node"),
  ("HANDLES", "the route registration names this handler"),
  ("RESOLVES", "the GraphQL operation maps to this resolver"),
  ("RENDERS", "a JSX site renders this component"),
  ("USES_HOOK", "a component calls this hook"),
  (
    "PUBLISHES",
    "a producer call names this topic, queue, or exchange",
  ),
  (
    "CONSUMES",
    "a consumer registration names this topic or queue",
  ),
  (
    "BINDS",
    "a binding declaration connects this exchange and queue",
  ),
  ("DOCUMENTS", "an env example file lists this variable"),
  (
    "CONTAINS",
    "a schema declaration contains this field or column",
  ),
  (
    "ALIASES",
    "a named client operation points at the shared Type.field contract node",
  ),
  ("EXTENDS", "a class declaration extends this type"),
  (
    "IMPLEMENTS",
    "a class declaration implements this interface",
  ),
  ("REFERENCES", "a static reference names this node"),
  ("DEFINES", "an extractor defines this node in a file"),
];

pub(crate) fn why_for(kind: &str) -> String {
  match WHY.iter().find(|(name, _)| *name == kind) {
    Some((_, why)) => (*why).to_owned(),
    None => format!("static {kind} edge; see provenance for the extractor"),
  }
}

/// `why` for one incident edge, with the P-38 shape (ADR-035) spelled out:
/// a generated GraphQL leaf `READS`/`WRITES` a collection directly, so the
/// generic SQL/ORM phrase would be misleading.
fn why_for_incident(central_kind: &str, neighbor_kind: &str, kind: &str) -> String {
  match (kind, central_kind, neighbor_kind) {
    ("READS", "gql", "collection") => "the operation reads this collection".to_owned(),
    ("WRITES", "gql", "collection") => "the operation writes this collection".to_owned(),
    ("READS", "collection", "gql") => "a GraphQL operation reads this collection".to_owned(),
    ("WRITES", "collection", "gql") => "a GraphQL operation writes this collection".to_owned(),
    _ => why_for(kind),
  }
}

struct ExtractorDoc {
  /// Name written to `Edge.source_extractor`.
  name: &'static str,
  /// Heading in docs/EXTRACTORS.md without the leading `### `.
  section: &'static str,
  /// Verbatim lines from the "Limitations" / "Does not see" paragraph.
  limitations: &'static [&'static str],
}

/// Only extractors with a documented limitations paragraph are listed.
/// `sql-migrations` has no such paragraph: `doc: null` is the honest answer.
const EXTRACTOR_DOCS: &[ExtractorDoc] = &[
  ExtractorDoc {
    name: "rust-core",
    section: "rust-core",
    limitations: &[
      r#"`macro_rules!`, `include!`, trait objects, `dyn`, async trait. Simple-name CALLS does not target a `fn` from an `impl` (N-10). An impl method: `fn:crate::mod::Type.method`. Method / UFCS CALLS — unique-name on `Type.method` (ambiguous → no edge)."#,
    ],
  },
  ExtractorDoc {
    name: "typescript-core",
    section: "typescript-core",
    limitations: &[
      r#"relative IMPORTS, `tsconfig` `paths` (+ `baseUrl`, JSONC, relative `extends`), bare IMPORTS → `pkg:name` (without `node_modules` / version / `fn` from the package). **CommonJS:** `require('spec')` (including side-effect and `require(...).default`) gives IMPORTS to `mod:`/`pkg:`"#,
      r#"`const X = require('./x')`, `const {a, b} = require('./x')` and `import * as X` additionally give IMPORTS to a `fn:`/`class:` with the same name in the target file. Method CALLS: unique-name to `fn:file#Class.method` (`obj.foo()` / `obj?.foo()` / `User.save()`, confidence 0.85)"#,
      r#"ambiguous → no edge"#,
      r#"test/spec targets do not take part in the unique-method fallback (otherwise `FakeModel.find` intercepts a production call)"#,
      r#"**inheritance:** if a type has no method of its own, it is looked up along the `EXTENDS` chain (`class Child extends Base`, `new Child().create()` / `this.create()` → `Base.create`, confidence 0.85)"#,
      r#"`this.foo()` resolves to a method of the current class (0.90)"#,
      r#"`new X().foo()` and `const x = new X(); x.foo()` — by the type of the local variable"#,
      r#"a free `fn:file#foo` does not take part in a unique `.foo`. CALLS from `export const handler = async () => {}` / `exports.handler = fn` / an object literal `field: { resolve() {} }` / `field: () => {}` / `const X = { resolve() {} }` / resolvers inside `fields: () => ({...})` are attributed to that fn. Bare `obj.error()` / `this.logger.warn()` without a type hint do **not** bind to the single `.error`/`.warn`/`.log`/… in the graph (`CommandLogger.error`)"#,
      r#"a typed `CommandLogger.error()` stays. Subscript / computed — skip. EXTENDS/IMPLEMENTS: a unique `class:` in the seed (same-file, otherwise exactly one `#Name`), confidence 0.90"#,
      r#"`interface` is not a kind. **Barrel re-export:** `export { x } from './mod'` gives IMPORTS from the barrel `mod:` to the `fn:`/`class:` in `./mod`"#,
      r#"`export * from './mod'` — to all named `fn:`/`class:` of that file (except `default`). An import through a barrel resolves in one hop (`import { x } from './barrel'` → `fn:` in the target module, confidence 0.85). **Class fields:** `this._client = createClient(...)` in a constructor + `this._client.method()` → CALLS to the class method that the factory creates/imports (confidence 0.80)"#,
      r#"the field is looked up within the file. `React.Component` / member / qualified — skip. `tsconfig.app.json` without `extends` from `tsconfig.json` — skip. Dynamic `import()` — skip. `require()` with a non-literal (`require(name)`, template `${}`) — skip. `this.<field>` is not resolved if the field is assigned by something other than a call (an object literal, a parameter), and does not distinguish identical field names in different classes of one file."#,
    ],
  },
  ExtractorDoc {
    name: "pg-queries",
    section: "pg-queries",
    limitations: &[
      r#"SQL through `$queryRaw` without a literal"#,
      r#"a query builder without a literal. Sequelize — [V0.4.md](V0.4.md) #5. Prisma — the `prisma` extractor. TypeORM — the `typeorm` extractor."#,
    ],
  },
  ExtractorDoc {
    name: "mongodb-queries",
    section: "mongodb-queries",
    limitations: &[
      r#"`db.collection(name)` / `collection(process.env.X)` / a template with `${}`"#,
      r#"an ident model name `mongoose.model(name)`"#,
      r#"an ambiguous ident (two models with one name and different collections)"#,
      r#"`User.find()` if the model is not bound in the file"#,
      r#"`this._model` in a base class if the collection is known only in a subclass (the base method code is not duplicated per subclass)"#,
      r#"an aggregation pipeline without a collection name."#,
    ],
  },
  ExtractorDoc {
    name: "axum-routes",
    section: "axum-routes",
    limitations: &[
      r#"a non-literal path"#,
      r#"`.nest("/api", subrouter)`"#,
      r#"middleware"#,
      r#"a MethodRouter without `.route`."#,
    ],
  },
  ExtractorDoc {
    name: "express-routes",
    section: "express-routes",
    limitations: &[
      r#"`app.use(dynamicRouter)`, a path from a variable, `app.use(fn)` without a path, re-exporting a Router"#,
      r#"CALLS from an inline handler are lost if the registration sits inside a `function` declaration (the TS extractor does not create a node for a nested inline handler)."#,
    ],
  },
  ExtractorDoc {
    name: "nestjs-routes",
    section: "nestjs-routes",
    limitations: &[
      r#"`setGlobalPrefix` from another file / a member (`config.api`) / `process.env`"#,
      r#"a path in `@Controller`/`@Get`/`@Post` — a bare ident from an import without a unique enum/object in the tree"#,
      r#"an ambiguous `ApiPath.x` (two different literals)"#,
      r#"a package only in `node_modules` / `dist` — **skip**, without a false `route:METHOD /` ([OQ-23](OPEN_QUESTIONS.md#oq-23-nest-controller--get--post--path-is-not-a-string-literal--v032-24))"#,
      r#"dynamic module registration without an AST pattern"#,
      r#"`@Query` / `@Mutation` / `@Resolver` (the graphql extractor)."#,
    ],
  },
  ExtractorDoc {
    name: "graphql",
    section: "graphql",
    limitations: &[
      r#"a schema assembled only at runtime"#,
      r#"stitched schemas"#,
      r#"Apollo arrow/anonymous"#,
      r#"`@Get`/`@Post` (that is nestjs-routes)"#,
      r#"a non-literal pick set, `namespace`/`scope`, more than one container level"#,
      r#"an imported `...object` spread (only a local object literal is expanded)"#,
      r#"an inherited CRUD method (no `RESOLVES`)"#,
      r#"dynamic field names"#,
      r#"a schema assembled from SDL strings in JS."#,
    ],
  },
  ExtractorDoc {
    name: "react-components",
    section: "react-components",
    limitations: &[
      r#"an HOC without a JSX tag and without `component={Ident}`"#,
      r#"render props without a JSX tag"#,
      r#"`component={userCard}` / `component="UserCard"` / html tags (`div`)"#,
      r#"`React.lazy(() => import('./missing'))` without a component in the module"#,
      r#"built-in `useState` / `useEffect` / …"#,
      r#"a JSX name from `import … from 'pkg'` (we do not emit unique-name to someone else's `component:#Name` in a monorepo)."#,
    ],
  },
  ExtractorDoc {
    name: "http-client",
    section: "http-client",
    limitations: &[
      r#"templated URLs with interpolation (`fetch(\`${base}${path}\`)`)"#,
      r#"`gql` with `${fragment}` / without an operation"#,
      r#"two different templates for one `*Document` name (ambiguous)"#,
      r#"an ident without a unique export (`useQuery(MissingDocument)`). `generated/` is not in the default ignore — if codegen writes there, add a glob to `ignore`"#,
      r#"`**/node_modules/` is already ignored. OpenAPI **without** generated files — spike v0.5 #8, no crate."#,
    ],
  },
  ExtractorDoc {
    name: "env-vars",
    section: "env-vars",
    limitations: &[
      r#"`.env`, `.env.local`, `.env.production`, runtime `std::env::var`, `process.env[var]`. A constructor / class field — no fallback to the module. The graph has no value field — only `env:NAME`. node-config: `config.has` / `config.util` / `config.get` with an ident or a template `${}`"#,
      r#"a mapping outside `custom-environment-variables.json` (`default.json` + `NODE_CONFIG`)"#,
      r#"fan-out > 10 env vars on one parent path."#,
    ],
  },
  ExtractorDoc {
    name: "sequelize",
    section: "sequelize",
    limitations: &[
      r#"a class name without `tableName` (no pluralize)"#,
      r#"an ident / a template with `${}`"#,
      r#"ORM columns"#,
      r#"`InjectModel(models.User)` (not an identifier)."#,
    ],
  },
  ExtractorDoc {
    name: "kafkajs",
    section: "kafkajs",
    limitations: &[
      r#"a bare ident topic"#,
      r#"an ambiguous `Type.member`"#,
      r#"an env prefix / `${}`"#,
      r#"`emitter.emit` without `kafka` in the object name."#,
    ],
  },
  ExtractorDoc {
    name: "prisma",
    section: "prisma",
    limitations: &[
      r#"`$queryRaw` / `$executeRaw` (pg-queries, if there is an SQL literal)"#,
      r#"relation fields"#,
      r#"an ident `@@map`"#,
      r#"pluralize without `@@map`"#,
      r#"the generated client in `node_modules`. Field-level: `select`/`data`/`where` given by a variable or a call"#,
      r#"spread (`...dto`), computed (`{ [key]: 1 }`), `undefined`"#,
      r#"`findMany()` without `select` (no columns — a row is read, not a field)"#,
      r#"aggregate `_count`/`_sum`/`_avg`/`_min`/`_max`"#,
      r#"`$transaction`."#,
    ],
  },
  ExtractorDoc {
    name: "typeorm",
    section: "typeorm",
    limitations: &[
      r#"an ident `name`"#,
      r#"relation fields without a column decorator"#,
      r#"`query()` raw SQL (pg-queries, if a literal)"#,
      r#"`createQueryBuilder`. Field-level: `select`/`where` in a variable or a call, spread/computed keys, a nested relation-`select`, `insert`/`upsert` without a literal object, a dotted path `increment`/`decrement` (`'profile.views'`)."#,
    ],
  },
  ExtractorDoc {
    name: "nextjs",
    section: "nextjs",
    limitations: &[
      r#"`layout.tsx` / `_lib` / intercepting `(.)`"#,
      r#"a Pages API method other than GET"#,
      r#"`middleware.ts`"#,
      r#"React RENDERS (already `react-components`)."#,
    ],
  },
  ExtractorDoc {
    name: "rabbitmq",
    section: "rabbitmq",
    limitations: &[
      r#"an ident / `${}`"#,
      r#"Nest `ClientProxy.emit` without amqplib"#,
      r#"definitions JSON / docker-compose."#,
    ],
  },
  ExtractorDoc {
    name: "clickhouse",
    section: "clickhouse",
    limitations: &[
      r#"PostgreSQL `CREATE TABLE` without ENGINE"#,
      r#"`pool.query('SELECT')` in a file without the clickhouse crate (pg-queries)"#,
      r#"an ident / `${}`. sql-migrations does not emit MergeTree as `table:`. Go ClickHouse — out of scope."#,
    ],
  },
  ExtractorDoc {
    name: "redux",
    section: "redux",
    limitations: &[
      r#"an ident / computed `state[name]`"#,
      r#"a `connect()` mapState without `useSelector`."#,
    ],
  },
  ExtractorDoc {
    name: "fastify",
    section: "fastify",
    limitations: &[
      r#"an ident path"#,
      r#"an anonymous handler"#,
      r#"`fastify.all`"#,
      r#"a prefix from another file / env."#,
    ],
  },
];
fn doc_for(name: &str) -> Option<(&'static str, &'static [&'static str])> {
  EXTRACTOR_DOCS
    .iter()
    .find(|entry| entry.name == name)
    .map(|entry| (entry.section, entry.limitations))
}

/// Extractors that usually create a node of this kind. This is a kind map,
/// not proof that a specific file was parsed by one of them.
const KIND_EXTRACTORS: &[(&str, &[&str])] = &[
  ("fn", &["rust-core", "typescript-core"]),
  ("class", &["rust-core", "typescript-core"]),
  ("mod", &["rust-core", "typescript-core"]),
  ("file", &["rust-core", "typescript-core"]),
  ("pkg", &["rust-core", "typescript-core"]),
  ("struct", &["rust-core"]),
  ("enum", &["rust-core"]),
  ("trait", &["rust-core"]),
  ("impl", &["rust-core"]),
  ("const", &["rust-core"]),
  ("macro", &["rust-core"]),
  ("crate", &["rust-core"]),
  (
    "route",
    &[
      "axum-routes",
      "express-routes",
      "nestjs-routes",
      "fastify",
      "nextjs",
    ],
  ),
  ("gql", &["graphql"]),
  ("gql_type", &["graphql"]),
  (
    "table",
    &["sql-migrations", "prisma", "typeorm", "sequelize"],
  ),
  (
    "column",
    &["sql-migrations", "prisma", "typeorm", "sequelize"],
  ),
  (
    "migration",
    &["sql-migrations", "prisma", "typeorm", "sequelize"],
  ),
  ("collection", &["mongodb-queries"]),
  ("ch_table", &["clickhouse"]),
  ("ch_column", &["clickhouse"]),
  ("ch_mv", &["clickhouse"]),
  ("env", &["env-vars"]),
  ("topic", &["kafkajs"]),
  ("queue", &["rabbitmq"]),
  ("exchange", &["rabbitmq"]),
  ("binding", &["rabbitmq"]),
  ("component", &["react-components"]),
  ("hook", &["react-components"]),
  ("slice", &["redux"]),
];

/// Documented node kinds with no default extractor (infra / reserved / unused).
#[cfg(test)]
const UNMAPPED_KINDS: &[&str] = &["mongo_field", "config", "service", "k8s"];

fn kind_extractors(kind: &str) -> &'static [&'static str] {
  KIND_EXTRACTORS
    .iter()
    .find(|(name, _)| *name == kind)
    .map(|(_, extractors)| *extractors)
    .unwrap_or(&[])
}

fn note_for(name: &str, basis: &str, edges: usize) -> ExtractorNote {
  let (doc, limitations) = match doc_for(name) {
    Some((section, lines)) => (
      Some(format!("docs/EXTRACTORS.md § {section}")),
      lines.iter().map(|line| (*line).to_owned()).collect(),
    ),
    None => (None, Vec::new()),
  };
  ExtractorNote {
    name: name.to_owned(),
    basis: basis.to_owned(),
    edges,
    doc,
    limitations,
  }
}

fn notes_for(kind: &str, counts: &BTreeMap<String, usize>) -> Vec<ExtractorNote> {
  let mut notes: Vec<ExtractorNote> = counts
    .iter()
    .map(|(name, edges)| note_for(name, "edges", *edges))
    .collect();
  for name in kind_extractors(kind) {
    if !counts.contains_key(*name) {
      notes.push(note_for(name, "node_kind", 0));
    }
  }
  notes.sort_by(|a, b| b.edges.cmp(&a.edges).then_with(|| a.name.cmp(&b.name)));
  notes
}

pub(crate) fn empty_explain(symbol: SymbolResponse) -> ExplainResponse {
  ExplainResponse {
    symbol,
    node: None,
    defined_by: None,
    incoming: Vec::new(),
    outgoing: Vec::new(),
    incoming_total: 0,
    outgoing_total: 0,
    omitted_by_limit: 0,
    extractors: Vec::new(),
    unlinked: None,
    unlinked_kind: None,
    advisory: BLAST_RADIUS_ADVISORY.to_owned(),
  }
}

pub(crate) fn explain_with_store(
  store: &GraphStore,
  name: &str,
  limit: usize,
) -> Result<ExplainResponse> {
  let resolved = resolve_symbol(store, name)?;
  let mut symbol = symbol_response(name, &resolved);

  let ResolveResult::Unique(id) = resolved else {
    return Ok(empty_explain(symbol));
  };

  let node = store
    .get_node(&id)?
    .with_context(|| format!("resolved node {id} missing from graph"))?;

  let mut incoming = Vec::new();
  let mut outgoing = Vec::new();
  let mut defined_by: Option<EdgeRef> = None;
  let mut extractor_counts: BTreeMap<String, usize> = BTreeMap::new();

  for incident in store.incident_edges(&id, &[])? {
    let is_defines = incident.edge.kind == "DEFINES";
    let direction = incident.direction.clone();
    // A new extractor-emitted kind must get a `why` phrase: this fails in debug
    // (tests, `cargo run`) instead of silently using the fallback.
    debug_assert!(
      WHY.iter().any(|(name, _)| *name == incident.edge.kind),
      "add a `why` phrase for new edge kind `{}`",
      incident.edge.kind
    );
    let why = why_for_incident(&node.kind, &incident.neighbor.kind, &incident.edge.kind);
    let edge = ExplainEdge {
      edge: edge_ref(incident),
      why,
    };
    if is_defines {
      // Only the definer (neighbor → this node) is `defined_by`. An outgoing
      // DEFINES points at a child this node defines, not at its own definer.
      if direction == EdgeDirection::In && defined_by.is_none() {
        defined_by = Some(edge.edge);
      }
      continue;
    }
    if let Some(provenance) = edge.edge.provenance.as_ref() {
      *extractor_counts
        .entry(provenance.extractor.clone())
        .or_default() += 1;
    }
    match direction {
      EdgeDirection::In => incoming.push(edge),
      EdgeDirection::Out => outgoing.push(edge),
    }
  }

  let incoming_total = incoming.len();
  let outgoing_total = outgoing.len();
  incoming.truncate(limit);
  outgoing.truncate(limit);
  let omitted_by_limit = (incoming_total - incoming.len()) + (outgoing_total - outgoing.len());

  let (unlinked, unlinked_kind) = match node.kind.as_str() {
    "route" => {
      if store.edges_out(&id, "HANDLES")?.is_empty() {
        (Some(UNLINKED_NO_HANDLER.to_owned()), Some("no_handler"))
      } else {
        (None, None)
      }
    }
    "gql" => {
      if store.edges_out(&id, "RESOLVES")?.is_empty() {
        (Some(UNLINKED_NO_RESOLVER.to_owned()), Some("no_resolver"))
      } else {
        (None, None)
      }
    }
    _ => (unlinked_reason(store, &id)?, None),
  };

  if let Some(note) = &unlinked {
    symbol.status = "unlinked".to_owned();
    let mut next = format!(
      "The symbol exists, but this path is incomplete: {note} Use references to inspect its known static edges."
    );
    if matches!(node.kind.as_str(), "route" | "gql") {
      next.push(' ');
      next.push_str(ROUTE_TO_DATA_NEXT);
    }
    symbol.next_step = Some(next);
  } else if incoming.is_empty() && outgoing.is_empty() {
    symbol.status = "no_edges".to_owned();
    symbol.next_step = Some(NO_EDGES_NEXT.to_owned());
  } else if matches!(node.kind.as_str(), "route" | "gql") {
    symbol.next_step = Some(ROUTE_TO_DATA_NEXT.to_owned());
  }

  if omitted_by_limit > 0 {
    let truncation =
      format!("{omitted_by_limit} edges not shown; narrow the symbol or read `references`.");
    symbol.next_step = Some(match symbol.next_step.take() {
      Some(existing) => format!("{existing} {truncation}"),
      None => truncation,
    });
  }
  symbol.partial = symbol.partial || omitted_by_limit > 0 || unlinked.is_some();
  let extractors = notes_for(&node.kind, &extractor_counts);

  Ok(ExplainResponse {
    symbol,
    node: Some(node_ref(node)),
    defined_by,
    incoming,
    outgoing,
    incoming_total,
    outgoing_total,
    omitted_by_limit,
    extractors,
    unlinked,
    unlinked_kind: unlinked_kind.map(str::to_owned),
    advisory: BLAST_RADIUS_ADVISORY.to_owned(),
  })
}

#[cfg(test)]
const EXTRACTORS_MD: &str = include_str!("../../../docs/EXTRACTORS.md");

#[cfg(test)]
mod tests {
  use super::*;
  use crate::extractor::ExtractResult;
  use crate::graph::{Edge, Node};
  use std::fs;
  use std::time::{SystemTime, UNIX_EPOCH};

  fn temp_db_path() -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
      "ctxspan-explain-{}-{}",
      std::process::id(),
      SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ))
  }

  fn node(id: &str, kind: &str, name: &str, path: &str) -> Node {
    Node {
      id: id.to_owned(),
      kind: kind.to_owned(),
      name: Some(name.to_owned()),
      path: Some(path.to_owned()),
      line: Some(10),
    }
  }

  fn observed(src: &str, dst: &str, kind: &str, confidence: f32) -> Edge {
    Edge::new(src, dst, kind, confidence).observed("src/evidence.ts", 57)
  }

  fn store_with(result: ExtractResult, extractor: &str) -> (std::path::PathBuf, GraphStore) {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store.replace_all(&result, extractor).unwrap();
    (path, store)
  }

  /// file DEFINES fn, fn WRITES column.
  fn write_fixture() -> ExtractResult {
    ExtractResult {
      nodes: vec![
        node("file:src/users.ts", "file", "users.ts", "src/users.ts"),
        node("fn:src/users.ts#saveUser", "fn", "saveUser", "src/users.ts"),
        node(
          "column:public.users.email",
          "column",
          "email",
          "migrations/0001_users.sql",
        ),
      ],
      edges: vec![
        observed(
          "file:src/users.ts",
          "fn:src/users.ts#saveUser",
          "DEFINES",
          0.95,
        ),
        observed(
          "fn:src/users.ts#saveUser",
          "column:public.users.email",
          "WRITES",
          0.8,
        ),
      ],
    }
  }

  #[test]
  fn explain_splits_incoming_and_outgoing_with_provenance() {
    let (path, store) = store_with(write_fixture(), "pg-queries");
    let resp = explain_with_store(&store, "column:public.users.email", 50).unwrap();

    assert_eq!(resp.symbol.status, "ok");
    assert_eq!(resp.incoming.len(), 1);
    assert!(resp.outgoing.is_empty());
    // A column is created by CONTAINS (table → column), not DEFINES; the fixture
    // only has DEFINES file → fn, so `defined_by` stays null here.
    assert!(resp.defined_by.is_none());
    let edge = &resp.incoming[0];
    assert_eq!(edge.edge.edge_kind, "WRITES");
    assert_eq!(edge.why, why_for("WRITES"));
    let provenance = edge.edge.provenance.as_ref().expect("provenance");
    assert_eq!(provenance.extractor, "pg-queries");
    assert_eq!(provenance.file.as_deref(), Some("src/evidence.ts"));
    assert_eq!(provenance.line, Some(57));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn explain_incoming_defines_is_not_in_lists() {
    let (path, store) = store_with(write_fixture(), "pg-queries");
    let resp = explain_with_store(&store, "fn:src/users.ts#saveUser", 50).unwrap();

    assert!(resp.incoming.iter().all(|e| e.edge.edge_kind != "DEFINES"));
    assert!(resp.outgoing.iter().all(|e| e.edge.edge_kind != "DEFINES"));
    assert_eq!(
      resp.defined_by.as_ref().map(|e| e.id.as_str()),
      Some("file:src/users.ts")
    );

    let _ = fs::remove_file(path);
  }

  #[test]
  fn explain_outgoing_defines_is_not_defined_by() {
    let graph = ExtractResult {
      nodes: vec![
        node("file:src/users.ts", "file", "users.ts", "src/users.ts"),
        node("mod:src/users", "mod", "users", "src/users.ts"),
      ],
      edges: vec![observed(
        "file:src/users.ts",
        "mod:src/users",
        "DEFINES",
        0.95,
      )],
    };
    let (path, store) = store_with(graph, "typescript-core");

    let file = explain_with_store(&store, "file:src/users.ts", 50).unwrap();
    assert!(file.defined_by.is_none());
    assert!(file.incoming.iter().all(|e| e.edge.edge_kind != "DEFINES"));
    assert!(file.outgoing.iter().all(|e| e.edge.edge_kind != "DEFINES"));

    let module = explain_with_store(&store, "mod:src/users", 50).unwrap();
    assert_eq!(
      module.defined_by.as_ref().map(|e| e.id.as_str()),
      Some("file:src/users.ts")
    );
    assert_eq!(
      module.defined_by.as_ref().map(|e| e.direction.as_str()),
      Some("in")
    );

    let _ = fs::remove_file(path);
  }

  #[test]
  fn why_phrases_match_real_target_kinds() {
    let graph = ExtractResult {
      nodes: vec![
        node(
          "component:src/App.tsx#App",
          "component",
          "App",
          "src/App.tsx",
        ),
        node("route:GET /x", "route", "GET /x", "src/app.ts"),
        node("fn:src/auth.ts#verify", "fn", "verify", "src/auth.ts"),
        node("env:JWT_SECRET", "env", "JWT_SECRET", ".env.example"),
        node("mod:src/auth", "mod", "auth", "src/auth.ts"),
        node("pkg:lodash", "pkg", "lodash", "src/auth.ts"),
      ],
      edges: vec![
        observed("component:src/App.tsx#App", "route:GET /x", "CALLS", 0.7),
        observed("fn:src/auth.ts#verify", "env:JWT_SECRET", "READS", 0.9),
        observed("mod:src/auth", "fn:src/auth.ts#verify", "IMPORTS", 0.9),
        observed("mod:src/auth", "pkg:lodash", "IMPORTS", 0.9),
      ],
    };
    let (path, store) = store_with(graph, "typescript-core");

    let route = explain_with_store(&store, "route:GET /x", 50).unwrap();
    assert_eq!(route.incoming[0].edge.edge_kind, "CALLS");
    assert_eq!(route.incoming[0].why, why_for("CALLS"));
    assert!(route.incoming[0].why.contains("targets this node"));

    let env = explain_with_store(&store, "env:JWT_SECRET", 50).unwrap();
    assert_eq!(env.incoming[0].edge.edge_kind, "READS");
    assert_eq!(env.incoming[0].why, why_for("READS"));
    assert!(env.incoming[0].why.contains("env"));

    let function = explain_with_store(&store, "fn:src/auth.ts#verify", 50).unwrap();
    assert_eq!(function.incoming[0].edge.edge_kind, "IMPORTS");
    assert_eq!(function.incoming[0].why, why_for("IMPORTS"));
    assert!(function.incoming[0].why.contains("resolves to this node"));

    let package = explain_with_store(&store, "pkg:lodash", 50).unwrap();
    assert_eq!(package.incoming[0].edge.edge_kind, "IMPORTS");
    assert_eq!(package.incoming[0].why, why_for("IMPORTS"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn explain_no_edges_sets_no_edges_and_kind_notes() {
    let graph = ExtractResult {
      nodes: vec![node(
        "fn:src/legacy.ts#orphan",
        "fn",
        "orphan",
        "src/legacy.ts",
      )],
      edges: vec![],
    };
    let (path, store) = store_with(graph, "typescript-core");
    let resp = explain_with_store(&store, "fn:src/legacy.ts#orphan", 50).unwrap();

    assert_eq!(resp.symbol.status, "no_edges");
    assert!(resp.node.is_some());
    assert!(resp.incoming.is_empty());
    assert!(resp.outgoing.is_empty());
    assert!(!resp.extractors.is_empty());
    assert!(resp.extractors.iter().all(|note| note.basis == "node_kind"));
    assert!(!resp.symbol.partial);
    assert!(resp
      .symbol
      .next_step
      .as_deref()
      .unwrap_or_default()
      .contains("not proof"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn explain_unlinked_column_names_the_reason() {
    let graph = ExtractResult {
      nodes: vec![
        node(
          "table:public.users",
          "table",
          "users",
          "migrations/0001_users.sql",
        ),
        node(
          "column:public.users.email",
          "column",
          "email",
          "migrations/0001_users.sql",
        ),
      ],
      edges: vec![observed(
        "table:public.users",
        "column:public.users.email",
        "CONTAINS",
        0.95,
      )],
    };
    let (path, store) = store_with(graph, "sql-migrations");
    let resp = explain_with_store(&store, "column:public.users.email", 50).unwrap();

    assert_eq!(resp.symbol.status, "unlinked");
    assert!(resp.symbol.partial);
    let unlinked = resp.unlinked.as_deref().unwrap_or_default();
    assert!(
      unlinked.contains("Dynamic") || unlinked.contains("ORM"),
      "{unlinked}"
    );
    assert!(resp.unlinked_kind.is_none());

    let _ = fs::remove_file(path);
  }

  #[test]
  fn explain_route_without_handles_sets_no_handler() {
    let graph = ExtractResult {
      nodes: vec![node(
        "route:GET /orphan",
        "route",
        "GET /orphan",
        "src/app.ts",
      )],
      edges: vec![],
    };
    let (path, store) = store_with(graph, "express-routes");
    let resp = explain_with_store(&store, "route:GET /orphan", 50).unwrap();

    assert_eq!(resp.symbol.status, "unlinked");
    assert_eq!(resp.unlinked_kind.as_deref(), Some("no_handler"));
    assert_eq!(resp.unlinked.as_deref(), Some(UNLINKED_NO_HANDLER));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn explain_gql_without_resolves_sets_no_resolver() {
    let graph = ExtractResult {
      nodes: vec![node(
        "gql:Query.orphan",
        "gql",
        "Query.orphan",
        "schema.graphql",
      )],
      edges: vec![],
    };
    let (path, store) = store_with(graph, "graphql");
    let resp = explain_with_store(&store, "gql:Query.orphan", 50).unwrap();

    assert_eq!(resp.symbol.status, "unlinked");
    assert_eq!(resp.unlinked_kind.as_deref(), Some("no_resolver"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn explain_ambiguous_returns_candidates_not_node() {
    let graph = ExtractResult {
      nodes: vec![
        node("fn:src/a.ts#save", "fn", "save", "src/a.ts"),
        node("fn:src/b.ts#save", "fn", "save", "src/b.ts"),
      ],
      edges: vec![],
    };
    let (path, store) = store_with(graph, "typescript-core");
    let resp = explain_with_store(&store, "save", 50).unwrap();

    assert_eq!(resp.symbol.status, "ambiguous");
    assert!(resp.node.is_none());
    assert_eq!(resp.symbol.candidates.len(), 2);
    assert!(resp.symbol.partial);

    let _ = fs::remove_file(path);
  }

  #[test]
  fn explain_not_found_has_next_step() {
    let (path, store) = store_with(write_fixture(), "pg-queries");
    let resp = explain_with_store(&store, "definitely_missing_symbol_xyz", 50).unwrap();

    assert_eq!(resp.symbol.status, "not_found");
    assert!(resp.node.is_none());
    assert!(resp
      .symbol
      .next_step
      .as_deref()
      .unwrap_or_default()
      .contains("find"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn explain_limit_truncates_both_directions() {
    let mut nodes = vec![node("fn:demo::hub", "fn", "hub", "src/lib.rs")];
    let mut edges = Vec::new();
    for index in 0..3 {
      let id = format!("fn:demo::in{index}");
      nodes.push(node(&id, "fn", &format!("in{index}"), "src/lib.rs"));
      edges.push(observed(&id, "fn:demo::hub", "CALLS", 0.9));
    }
    for index in 0..2 {
      let id = format!("fn:demo::out{index}");
      nodes.push(node(&id, "fn", &format!("out{index}"), "src/lib.rs"));
      edges.push(observed("fn:demo::hub", &id, "CALLS", 0.9));
    }
    let (path, store) = store_with(ExtractResult { nodes, edges }, "rust-core");
    let resp = explain_with_store(&store, "fn:demo::hub", 1).unwrap();

    assert_eq!(resp.incoming.len(), 1);
    assert_eq!(resp.outgoing.len(), 1);
    assert_eq!(resp.incoming_total, 3);
    assert_eq!(resp.outgoing_total, 2);
    assert_eq!(resp.omitted_by_limit, 3);
    assert!(resp.symbol.partial);
    assert!(resp
      .symbol
      .next_step
      .as_deref()
      .unwrap_or_default()
      .contains("not shown"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn explain_unknown_extractor_gets_no_invented_limitations() {
    let graph = ExtractResult {
      nodes: vec![
        node("fn:src/a.ts#save", "fn", "save", "src/a.ts"),
        node(
          "column:public.users.email",
          "column",
          "email",
          "migrations/1.sql",
        ),
      ],
      edges: vec![observed(
        "fn:src/a.ts#save",
        "column:public.users.email",
        "WRITES",
        0.8,
      )],
    };
    let (path, store) = store_with(graph, "mystery");
    let resp = explain_with_store(&store, "column:public.users.email", 50).unwrap();

    let note = resp
      .extractors
      .iter()
      .find(|note| note.name == "mystery")
      .expect("mystery note");
    assert_eq!(note.basis, "edges");
    assert_eq!(note.edges, 1);
    assert!(note.doc.is_none());
    assert!(note.limitations.is_empty());

    let _ = fs::remove_file(path);
  }

  #[test]
  fn explain_notes_are_sorted_by_edges_then_name() {
    let store = {
      let path = temp_db_path();
      let _ = fs::remove_file(&path);
      let mut store = GraphStore::open(&path).unwrap();
      store
        .replace_all(
          &ExtractResult {
            nodes: vec![
              node("fn:src/a.ts#save", "fn", "save", "src/a.ts"),
              node("fn:src/b.ts#read", "fn", "read", "src/b.ts"),
              node(
                "column:public.users.email",
                "column",
                "email",
                "migrations/1.sql",
              ),
            ],
            edges: vec![
              observed(
                "fn:src/a.ts#save",
                "column:public.users.email",
                "WRITES",
                0.8,
              ),
              observed(
                "fn:src/b.ts#read",
                "column:public.users.email",
                "READS",
                0.8,
              ),
            ],
          },
          "pg-queries",
        )
        .unwrap();
      store
        .upsert_graph(
          &ExtractResult {
            nodes: vec![node(
              "table:public.users",
              "table",
              "users",
              "migrations/1.sql",
            )],
            edges: vec![observed(
              "table:public.users",
              "column:public.users.email",
              "CONTAINS",
              0.95,
            )],
          },
          "sql-migrations",
        )
        .unwrap();
      (path, store)
    };

    let first = explain_with_store(&store.1, "column:public.users.email", 50).unwrap();
    let second = explain_with_store(&store.1, "column:public.users.email", 50).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.extractors[0].name, "pg-queries");
    assert_eq!(first.extractors[0].edges, 2);
    assert_eq!(first.extractors[1].name, "sql-migrations");
    assert_eq!(first.extractors[1].edges, 1);

    let _ = fs::remove_file(store.0);
  }

  #[test]
  fn why_table_covers_every_extracted_edge_kind() {
    let kinds = [
      "CALLS",
      "IMPORTS",
      "READS",
      "WRITES",
      "HANDLES",
      "RESOLVES",
      "RENDERS",
      "USES_HOOK",
      "PUBLISHES",
      "CONSUMES",
      "BINDS",
      "DOCUMENTS",
      "CONTAINS",
      "ALIASES",
      "EXTENDS",
      "IMPLEMENTS",
      "REFERENCES",
      "DEFINES",
    ];
    let table: Vec<&str> = WHY.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(table.len(), kinds.len());
    for kind in kinds {
      assert!(table.contains(&kind), "missing why for {kind}");
    }

    let fallback = why_for("MYSTERY");
    assert!(fallback.contains("MYSTERY"));
    for banned in ["probably", "likely", "safe"] {
      assert!(!fallback.contains(banned), "{fallback}");
    }
  }

  #[test]
  fn limitations_are_verbatim_in_extractors_doc() {
    for entry in EXTRACTOR_DOCS {
      assert!(
        EXTRACTORS_MD.contains(&format!("### {}", entry.section)),
        "missing section for {}",
        entry.name
      );
      assert!(
        !entry.limitations.is_empty(),
        "empty limitations: {}",
        entry.name
      );
      for limitation in entry.limitations {
        assert!(
          EXTRACTORS_MD.contains(limitation),
          "docs/EXTRACTORS.md drifted from {}: {limitation}",
          entry.name
        );
      }
      let (section, lines) = doc_for(entry.name).expect("doc for listed extractor");
      assert_eq!(section, entry.section);
      assert_eq!(lines.len(), entry.limitations.len());
    }
    assert!(doc_for("sql-migrations").is_none());
  }

  #[test]
  fn kind_to_extractor_map_covers_documented_node_kinds() {
    let documented = [
      "file",
      "mod",
      "crate",
      "fn",
      "struct",
      "enum",
      "trait",
      "impl",
      "const",
      "macro",
      "class",
      "pkg",
      "component",
      "hook",
      "route",
      "gql",
      "gql_type",
      "table",
      "column",
      "migration",
      "collection",
      "mongo_field",
      "ch_table",
      "ch_column",
      "ch_mv",
      "topic",
      "exchange",
      "queue",
      "binding",
      "slice",
      "env",
      "config",
      "service",
      "k8s",
    ];
    for kind in documented {
      assert!(
        !kind_extractors(kind).is_empty() || UNMAPPED_KINDS.contains(&kind),
        "node kind {kind} is neither mapped nor explicitly unmapped"
      );
    }
  }

  #[test]
  fn explain_gql_leaf_spells_out_the_collection_direction() {
    let fixture = ExtractResult {
      nodes: vec![
        node(
          "gql:Query.job",
          "gql",
          "Query.job",
          "src/schema/queries/job.js",
        ),
        node(
          "gql:Query.job.list",
          "gql",
          "Query.job.list",
          "src/schema/queries/job.js",
        ),
        node("collection:Job", "collection", "Job", "src/models/Job.js"),
      ],
      edges: vec![
        observed("gql:Query.job", "gql:Query.job.list", "CONTAINS", 0.9),
        observed("gql:Query.job.list", "collection:Job", "READS", 0.85),
      ],
    };
    let (path, store) = store_with(fixture, "graphql");
    let resp = explain_with_store(&store, "gql:Query.job.list", 50).unwrap();

    let reads = resp
      .outgoing
      .iter()
      .find(|edge| edge.edge.edge_kind == "READS")
      .expect("READS");
    assert_eq!(reads.why, "the operation reads this collection");
    let contains = resp
      .incoming
      .iter()
      .find(|edge| edge.edge.edge_kind == "CONTAINS")
      .expect("CONTAINS");
    assert_eq!(
      contains.why,
      "a schema declaration contains this field or column"
    );

    // From the collection side the same edge is phrased for the reader.
    let collection = explain_with_store(&store, "collection:Job", 50).unwrap();
    let incoming = collection
      .incoming
      .iter()
      .find(|edge| edge.edge.edge_kind == "READS")
      .expect("collection READS");
    assert_eq!(incoming.why, "a GraphQL operation reads this collection");

    let _ = fs::remove_file(path);
  }
}
