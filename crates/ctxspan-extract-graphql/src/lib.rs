mod apollo;
mod graphql_js;
mod module_facts;
mod p38;
mod parse;
mod schema;

use std::collections::{HashMap, HashSet};
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::apollo::extract_apollo_resolvers;
use crate::graphql_js::{collect_local_objects, collect_roots, GraphqlJsOutput, ModuleIndex};
use crate::module_facts::ParsedFacts;
use crate::parse::{is_graphql_file, is_ts_file, parse_source};
use crate::schema::extract_schema;

pub const CONFIDENCE: f32 = 0.90;

const GQL_DECORATORS: &[(&str, &str)] = &[
  ("Query", "Query"),
  ("Mutation", "Mutation"),
  ("Subscription", "Subscription"),
];

const SKIP_HTTP: &[&str] = &["Get", "Post", "Put", "Patch", "Delete"];

#[derive(Debug, Default, Clone, Copy)]
pub struct GraphqlExtractor;

impl Extractor for GraphqlExtractor {
  fn name(&self) -> &str {
    "graphql"
  }

  fn files_of_interest(&self, files: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    files
      .iter()
      .filter(|path| is_ts_file(path) || is_graphql_file(path))
      .cloned()
      .collect()
  }

  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
    let repo_root = ctx
      .repo_root
      .canonicalize()
      .unwrap_or_else(|_| ctx.repo_root.clone());

    let seed_fns: Vec<Node> = ctx
      .seed_nodes
      .iter()
      .filter(|n| n.kind == "fn")
      .cloned()
      .collect();
    let resolver = HandlerResolver::from_seed(&seed_fns);

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    // Schema files emit inline (file order); TS is parsed in parallel and
    // processed afterwards, exactly as the sequential loop did.
    for relative in &ctx.files {
      if !is_graphql_file(relative) {
        continue;
      }
      let absolute = repo_root.join(relative);
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      extract_schema(&source, &file_path, &mut nodes, &mut edges);
    }

    let ts_files: Vec<std::path::PathBuf> = ctx
      .files
      .iter()
      .filter(|relative| is_ts_file(relative))
      .cloned()
      .collect();
    let parsed: Vec<(String, String, tree_sitter::Tree)> =
      ctx.map_files(&ts_files, |_, relative| {
        let absolute = repo_root.join(relative);
        let file_path = relative.to_string_lossy().replace('\\', "/");
        let source =
          fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
        let tree = parse_source(&source, &file_path)?;
        Ok((file_path, source, tree))
      })?;

    // graphql-js programmatic schema: module facts, then module shapes (with
    // barrel/re-export following), then GraphQLObjectType roots.
    let indexed_files: HashSet<String> = ctx
      .files
      .iter()
      .map(|p| p.to_string_lossy().replace('\\', "/"))
      .collect();
    let facts = ParsedFacts::build(&parsed, &indexed_files);
    let modules = ModuleIndex::build(&parsed, facts, &indexed_files);
    let mut programmatic = GraphqlJsOutput {
      nodes: Vec::new(),
      edges: Vec::new(),
    };
    for (file_path, source, tree) in &parsed {
      let locals = collect_local_objects(tree.root_node(), source);
      collect_roots(
        tree.root_node(),
        source,
        file_path,
        &modules,
        &resolver,
        &locals,
        &mut programmatic,
      );
    }
    nodes.extend(programmatic.nodes);
    edges.extend(programmatic.edges);

    for (file_path, source, tree) in &parsed {
      collect_resolvers(
        tree.root_node(),
        source,
        file_path,
        &resolver,
        &mut nodes,
        &mut edges,
      );
      extract_apollo_resolvers(
        tree.root_node(),
        source,
        file_path,
        &resolver,
        &mut nodes,
        &mut edges,
      );
    }

    Ok(ExtractResult { nodes, edges })
  }
}

pub(crate) struct HandlerResolver {
  by_path_name: HashMap<(String, String), String>,
  by_name: HashMap<String, Vec<String>>,
}

impl HandlerResolver {
  fn from_seed(seed_fns: &[Node]) -> Self {
    let mut by_path_name = HashMap::new();
    let mut by_name: HashMap<String, Vec<String>> = HashMap::new();
    for node in seed_fns {
      let Some(name) = fn_name(node) else {
        continue;
      };
      if let Some(path) = node.path.clone() {
        by_path_name.insert((path, name.clone()), node.id.clone());
      }
      by_name.entry(name).or_default().push(node.id.clone());
    }
    Self {
      by_path_name,
      by_name,
    }
  }

  pub(crate) fn resolve(&self, file_path: &str, class_method: &str) -> Option<String> {
    if let Some(id) = self
      .by_path_name
      .get(&(file_path.to_owned(), class_method.to_owned()))
    {
      return Some(id.clone());
    }
    // `module.exports = { accessRequestCreate }` shorthand: the resolver lives
    // on the local object constant as `accessRequestCreate.resolve`.
    let with_resolve = format!("{class_method}.resolve");
    if let Some(id) = self
      .by_path_name
      .get(&(file_path.to_owned(), with_resolve.clone()))
    {
      return Some(id.clone());
    }
    let matches = self.by_name.get(class_method)?;
    if matches.len() == 1 {
      Some(matches[0].clone())
    } else {
      None
    }
  }

  /// Strict membership: `<file>#<Class.method>` is declared in that file.
  /// Unlike `resolve`, there is no name-only fallback, so an inherited method
  /// is never attributed to a subclass.
  pub(crate) fn has_id(&self, file_path: &str, class_method: &str) -> bool {
    self
      .by_path_name
      .contains_key(&(file_path.to_owned(), class_method.to_owned()))
  }
}

fn fn_name(node: &Node) -> Option<String> {
  if let Some(name) = node.name.clone() {
    return Some(name);
  }
  let id = node.id.strip_prefix("fn:")?;
  id.rsplit_once('#').map(|(_, name)| name.to_owned())
}

fn collect_resolvers(
  node: TsNode,
  source: &str,
  file_path: &str,
  resolver: &HandlerResolver,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "class_declaration" {
    extract_resolver_class(node, source, file_path, resolver, nodes, edges);
  }
  for i in 0..node.named_child_count() {
    collect_resolvers(
      node.named_child(i).unwrap(),
      source,
      file_path,
      resolver,
      nodes,
      edges,
    );
  }
}

fn extract_resolver_class(
  class: TsNode,
  source: &str,
  file_path: &str,
  resolver: &HandlerResolver,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  let Some(class_name) = class
    .child_by_field_name("name")
    .map(|n| node_text(n, source))
  else {
    return;
  };
  let Some(body) = class.child_by_field_name("body") else {
    return;
  };

  let mut pending_decorators = Vec::new();
  for i in 0..body.named_child_count() {
    let member = body.named_child(i).unwrap();
    if member.kind() == "decorator" {
      pending_decorators.push(member);
      continue;
    }
    if member.kind() != "method_definition" {
      pending_decorators.clear();
      continue;
    }
    let method_name = member
      .child_by_field_name("name")
      .map(|n| node_text(n, source));
    let Some(method_name) = method_name else {
      pending_decorators.clear();
      continue;
    };
    if method_name == "constructor" {
      pending_decorators.clear();
      continue;
    }
    let gql_op = method_gql_op_from(&pending_decorators, source, &method_name);
    pending_decorators.clear();
    let Some((op_type, op_name, line)) = gql_op else {
      continue;
    };
    let class_method = format!("{class_name}.{method_name}");
    let Some(fn_id) = resolver.resolve(file_path, &class_method) else {
      continue;
    };
    push_resolves(nodes, edges, &op_type, &op_name, &fn_id, file_path, line);
  }
}

fn method_gql_op_from(
  decorators: &[TsNode],
  source: &str,
  method_name: &str,
) -> Option<(String, String, u32)> {
  for decorator in decorators {
    let Some((name, arg)) = decorator_call(*decorator, source) else {
      continue;
    };
    if SKIP_HTTP.contains(&name.as_str()) {
      return None;
    }
    if let Some(op_type) = gql_op_type(&name) {
      let op_name = arg.unwrap_or_else(|| method_name.to_owned());
      return Some((op_type, op_name, decorator_evidence_line(*decorator)));
    }
  }
  None
}

fn decorator_evidence_line(decorator: TsNode) -> u32 {
  let Some(inner) = decorator.named_child(0) else {
    return line_number(decorator.start_position().row);
  };
  if inner.kind() == "call_expression" {
    if let Some(first) = inner
      .child_by_field_name("arguments")
      .and_then(|args| args.named_child(0))
    {
      return line_number(first.start_position().row);
    }
  }
  line_number(decorator.start_position().row)
}

fn decorator_call(decorator: TsNode, source: &str) -> Option<(String, Option<String>)> {
  let inner = decorator.named_child(0)?;
  match inner.kind() {
    "identifier" => Some((node_text(inner, source), None)),
    "call_expression" => {
      let function = inner.child_by_field_name("function")?;
      let name = match function.kind() {
        "identifier" => node_text(function, source),
        "member_expression" => node_text(function.child_by_field_name("property")?, source),
        _ => return None,
      };
      let arg = inner
        .child_by_field_name("arguments")
        .and_then(|args| args.named_child(0))
        .and_then(|first| string_literal_text(first, source));
      Some((name, arg))
    }
    _ => None,
  }
}

fn gql_op_type(name: &str) -> Option<String> {
  GQL_DECORATORS
    .iter()
    .find(|(ident, _)| *ident == name)
    .map(|(_, op)| (*op).to_owned())
}

pub(crate) fn push_resolves(
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
  op_type: &str,
  op_name: &str,
  fn_id: &str,
  file_path: &str,
  line: u32,
) {
  push_resolves_with(
    nodes, edges, op_type, op_name, fn_id, file_path, line, CONFIDENCE,
  );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn push_resolves_with(
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
  op_type: &str,
  op_name: &str,
  fn_id: &str,
  file_path: &str,
  line: u32,
  confidence: f32,
) {
  let qualifier = format!("{op_type}.{op_name}");
  let gql_id = format!("gql:{qualifier}");
  push_resolves_edge(
    nodes, edges, &gql_id, &qualifier, fn_id, file_path, line, confidence,
  );
}

/// One `RESOLVES` on an arbitrary `gql:` id (a root, a container or a nested
/// leaf), creating the node when a resolver is the first thing to name it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn push_resolves_edge(
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
  gql_id: &str,
  qualifier: &str,
  fn_id: &str,
  file_path: &str,
  line: u32,
  confidence: f32,
) {
  if !nodes.iter().any(|n| n.id == gql_id) {
    nodes.push(Node {
      id: gql_id.to_owned(),
      kind: "gql".to_owned(),
      name: Some(qualifier.to_owned()),
      path: Some(file_path.to_owned()),
      line: Some(line),
    });
  }
  if edges
    .iter()
    .any(|e| e.src == gql_id && e.dst == fn_id && e.kind == "RESOLVES")
  {
    return;
  }
  edges.push(Edge::new(gql_id.to_owned(), fn_id, "RESOLVES", confidence).observed(file_path, line));
}

fn string_literal_text(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "string" {
    return None;
  }
  Some(unquote(&node_text(node, source)))
}

fn unquote(s: &str) -> String {
  let s = s.trim();
  if s.len() >= 2 {
    let bytes = s.as_bytes();
    if (bytes[0] == b'"' && bytes[s.len() - 1] == b'"')
      || (bytes[0] == b'\'' && bytes[s.len() - 1] == b'\'')
    {
      return s[1..s.len() - 1].to_owned();
    }
  }
  s.to_owned()
}

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;
  use std::sync::atomic::{AtomicU64, Ordering};

  fn extract_files(files: &[(&str, String)], seed: &[Node]) -> ExtractResult {
    let owned: Vec<(String, String)> = files
      .iter()
      .map(|(path, source)| ((*path).to_owned(), source.clone()))
      .collect();
    let borrowed: Vec<(&str, &str)> = owned
      .iter()
      .map(|(path, source)| (path.as_str(), source.as_str()))
      .collect();
    extract_with_seed(&borrowed, seed)
  }

  fn extract_with_seed(files: &[(&str, &str)], seed: &[Node]) -> ExtractResult {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-graphql-extract-{}-{}-{}",
      std::process::id(),
      COUNTER.fetch_add(1, Ordering::Relaxed),
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    for (rel, content) in files {
      let path = tmp.join(rel);
      if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
      }
      std::fs::write(path, content).unwrap();
    }

    let ctx = ExtractContext::with_seed(
      &tmp,
      files.iter().map(|(rel, _)| PathBuf::from(*rel)).collect(),
      seed.to_vec(),
      Vec::new(),
    );
    let result = GraphqlExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  fn seed_fn(id: &str, name: &str, path: &str) -> Node {
    Node {
      id: id.to_owned(),
      kind: "fn".to_owned(),
      name: Some(name.to_owned()),
      path: Some(path.to_owned()),
      line: None,
    }
  }

  fn has_node(result: &ExtractResult, id: &str) -> bool {
    result.nodes.iter().any(|node| node.id == id)
  }

  fn gql_ids(result: &ExtractResult) -> Vec<String> {
    result
      .nodes
      .iter()
      .filter(|node| node.kind == "gql")
      .map(|node| node.id.clone())
      .collect()
  }

  fn resolve_confidence(result: &ExtractResult, gql: &str, fn_id: &str) -> Option<f32> {
    result
      .edges
      .iter()
      .find(|edge| edge.kind == "RESOLVES" && edge.src == gql && edge.dst == fn_id)
      .map(|edge| edge.confidence)
  }

  fn resolve_count(result: &ExtractResult, gql: &str) -> usize {
    result
      .edges
      .iter()
      .filter(|edge| edge.kind == "RESOLVES" && edge.src == gql)
      .count()
  }

  fn defines(result: &ExtractResult, file: &str, gql: &str) -> bool {
    result
      .edges
      .iter()
      .any(|edge| edge.kind == "DEFINES" && edge.src == format!("file:{file}") && edge.dst == gql)
  }

  fn query_root(spread: &str) -> String {
    format!(
      "const {{GraphQLObjectType}} = require('graphql');\nmodule.exports = new GraphQLSchema({{query: new GraphQLObjectType({{name: 'Query', fields: {{{spread}}}}}),}});\n"
    )
  }

  fn mutation_root(spread: &str) -> String {
    format!(
      "const {{GraphQLObjectType}} = require('graphql');\nmodule.exports = new GraphQLSchema({{mutation: new GraphQLObjectType({{name: 'Mutation', fields: {{{spread}}}}}),}});\n"
    )
  }

  fn subscription_root(spread: &str) -> String {
    format!(
      "const {{GraphQLObjectType}} = require('graphql');\nmodule.exports = new GraphQLSchema({{subscription: new GraphQLObjectType({{name: 'Subscription', fields: {{{spread}}}}}),}});\n"
    )
  }

  fn resolves(result: &ExtractResult, gql: &str, fn_id: &str) -> bool {
    result
      .edges
      .iter()
      .any(|e| e.kind == "RESOLVES" && e.src == gql && e.dst == fn_id && e.confidence >= 0.85)
  }

  #[test]
  fn query_method_name() {
    let seed = vec![seed_fn(
      "fn:src/users.resolver.ts#UsersResolver.users",
      "UsersResolver.users",
      "src/users.resolver.ts",
    )];
    let source = r#"
@Resolver()
export class UsersResolver {
  @Query()
  users() {}
}
"#;
    let result = extract_with_seed(&[("src/users.resolver.ts", source)], &seed);
    assert!(resolves(
      &result,
      "gql:Query.users",
      "fn:src/users.resolver.ts#UsersResolver.users"
    ));
  }

  #[test]
  fn query_custom_name() {
    let seed = vec![seed_fn(
      "fn:src/users.resolver.ts#UsersResolver.list",
      "UsersResolver.list",
      "src/users.resolver.ts",
    )];
    let source = r#"
@Resolver()
export class UsersResolver {
  @Query('custom')
  list() {}
}
"#;
    let result = extract_with_seed(&[("src/users.resolver.ts", source)], &seed);
    assert!(resolves(
      &result,
      "gql:Query.custom",
      "fn:src/users.resolver.ts#UsersResolver.list"
    ));
  }

  #[test]
  fn mutation_method_name() {
    let seed = vec![seed_fn(
      "fn:src/users.resolver.ts#UsersResolver.createUser",
      "UsersResolver.createUser",
      "src/users.resolver.ts",
    )];
    let source = r#"
@Resolver()
export class UsersResolver {
  @Mutation()
  createUser() {}
}
"#;
    let result = extract_with_seed(&[("src/users.resolver.ts", source)], &seed);
    assert!(resolves(
      &result,
      "gql:Mutation.createUser",
      "fn:src/users.resolver.ts#UsersResolver.createUser"
    ));
  }

  #[test]
  fn subscription_method_name() {
    let seed = vec![seed_fn(
      "fn:src/users.resolver.ts#UsersResolver.userAdded",
      "UsersResolver.userAdded",
      "src/users.resolver.ts",
    )];
    let source = r#"
@Resolver()
export class UsersResolver {
  @Subscription()
  userAdded() {}
}
"#;
    let result = extract_with_seed(&[("src/users.resolver.ts", source)], &seed);
    assert!(resolves(
      &result,
      "gql:Subscription.userAdded",
      "fn:src/users.resolver.ts#UsersResolver.userAdded"
    ));
  }

  #[test]
  fn subscription_custom_name() {
    let seed = vec![seed_fn(
      "fn:src/users.resolver.ts#UsersResolver.listen",
      "UsersResolver.listen",
      "src/users.resolver.ts",
    )];
    let source = r#"
@Resolver()
export class UsersResolver {
  @Subscription('custom')
  listen() {}
}
"#;
    let result = extract_with_seed(&[("src/users.resolver.ts", source)], &seed);
    assert!(resolves(
      &result,
      "gql:Subscription.custom",
      "fn:src/users.resolver.ts#UsersResolver.listen"
    ));
  }

  #[test]
  fn schema_subscription_fields() {
    let source = r#"
type Subscription {
  userAdded: User
}
"#;
    let result = extract_with_seed(&[("schema.graphql", source)], &[]);
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "gql:Subscription.userAdded"));
    assert!(result.edges.iter().any(|e| {
      e.src == "file:schema.graphql" && e.dst == "gql:Subscription.userAdded" && e.kind == "DEFINES"
    }));
  }

  #[test]
  fn graphql_js_object_schema_and_require_spread() {
    let seed = vec![seed_fn(
      "fn:src/schema/queries/accessRequests.js#listUsers",
      "listUsers",
      "src/schema/queries/accessRequests.js",
    )];
    let field_module = r#"
function listUsers() {}
module.exports = {
  accessRequests: {
    type: SomeType,
    async resolve(parent, args, context) { return parent; },
  },
  direct: async () => 1,
  delegated: { resolve: listUsers },
};
"#;
    let root = r#"
const {GraphQLObjectType} = require('graphql');
module.exports = new GraphQLSchema({
  query: new GraphQLObjectType({
    name: 'Query',
    fields: {
      ...require('./queries/accessRequests'),
      inline: { resolve: () => 1 },
    },
  }),
});
"#;
    let result = extract_with_seed(
      &[
        ("src/schema/index.js", root),
        ("src/schema/queries/accessRequests.js", field_module),
      ],
      &seed,
    );

    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "gql:Query.accessRequests"));
    assert!(result.edges.iter().any(|e| {
      e.src == "gql:Query.accessRequests"
        && e.dst == "fn:src/schema/queries/accessRequests.js#accessRequests.resolve"
        && e.kind == "RESOLVES"
    }));
    assert!(result.edges.iter().any(|e| {
      e.src == "gql:Query.direct"
        && e.dst == "fn:src/schema/queries/accessRequests.js#direct"
        && e.kind == "RESOLVES"
    }));
    assert!(result.edges.iter().any(|e| {
      e.src == "gql:Query.delegated"
        && e.dst == "fn:src/schema/queries/accessRequests.js#listUsers"
        && e.kind == "RESOLVES"
    }));
    assert!(result.edges.iter().any(|e| {
      e.src == "gql:Query.inline"
        && e.dst == "fn:src/schema/index.js#inline.resolve"
        && e.kind == "RESOLVES"
    }));
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "DEFINES" && e.src == "file:src/schema/queries/accessRequests.js" }));
  }

  #[test]
  fn graphql_js_resolver_factory_call_resolves() {
    let seed = vec![seed_fn(
      "fn:src/schema/mutations/orgRole.js#buildOrgRolesResolver",
      "buildOrgRolesResolver",
      "src/schema/mutations/orgRole.js",
    )];
    let field_module = r#"
const buildOrgRolesResolver = ({permission}) => async (parent, args, context) => context;
const orgRoleAssign = {
  type: SomeType,
  resolve: buildOrgRolesResolver({permission: 'users.assign_org_role'}),
};
module.exports = {orgRoleAssign};
"#;
    let root = r#"
const {GraphQLObjectType} = require('graphql');
module.exports = new GraphQLSchema({
  mutation: new GraphQLObjectType({
    name: 'Mutation',
    fields: {
      ...require('./mutations/orgRole'),
    },
  }),
});
"#;
    let result = extract_with_seed(
      &[
        ("src/schema/index.js", root),
        ("src/schema/mutations/orgRole.js", field_module),
      ],
      &seed,
    );

    assert!(resolves(
      &result,
      "gql:Mutation.orgRoleAssign",
      "fn:src/schema/mutations/orgRole.js#buildOrgRolesResolver"
    ));
  }

  #[test]
  fn graphql_js_shorthand_const_object_resolves() {
    let seed = vec![seed_fn(
      "fn:src/schema/mutations/accessRequest.js#accessRequestCreate.resolve",
      "accessRequestCreate.resolve",
      "src/schema/mutations/accessRequest.js",
    )];
    let field_module = r#"
const accessRequestCreate = {
  type: SomeType,
  async resolve(parent, args, context) { return parent; },
};
module.exports = {accessRequestCreate};
"#;
    let root = r#"
const {GraphQLObjectType} = require('graphql');
module.exports = new GraphQLSchema({
  mutation: new GraphQLObjectType({
    name: 'Mutation',
    fields: {
      ...require('./mutations/accessRequest'),
    },
  }),
});
"#;
    let result = extract_with_seed(
      &[
        ("src/schema/index.js", root),
        ("src/schema/mutations/accessRequest.js", field_module),
      ],
      &seed,
    );

    assert!(resolves(
      &result,
      "gql:Mutation.accessRequestCreate",
      "fn:src/schema/mutations/accessRequest.js#accessRequestCreate.resolve"
    ));
  }

  #[test]
  fn graphql_js_mixin_common_resolve_is_field_resolver() {
    let field_module = r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const ActivityLogType = require('../../types/ActivityLog');

const queries = queryMixin({
  type: ActivityLogType,
  commonResolve: (parent, args, context) => {
    return context;
  },
});

module.exports = {
  activityLog: queries.activityLog,
};
"#;
    let root = r#"
const {GraphQLObjectType} = require('graphql');
module.exports = new GraphQLSchema({
  query: new GraphQLObjectType({
    name: 'Query',
    fields: {
      ...require('./queries/activityLog'),
    },
  }),
});
"#;
    let result = extract_with_seed(
      &[
        ("src/schema/index.js", root),
        ("src/schema/queries/activityLog.js", field_module),
      ],
      &[],
    );

    assert!(resolves(
      &result,
      "gql:Query.activityLog",
      "fn:src/schema/queries/activityLog.js#commonResolve"
    ));
  }

  #[test]
  fn graphql_js_namespaced_mixin_emits_root_not_extensions() {
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/account')"),
      ),
      (
        "src/schema/queries/account.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {AccountType} = require('../../types/AccountType');

module.exports = {
  ...queryMixin({
    type: AccountType,
    commonResolve(parent, args, context) {
      return context;
    },
    extensions: {
      count: {
        resolve() { return 1; },
      },
    },
  }),
};
"#
        .to_string(),
      ),
      (
        "src/types/AccountType.ts",
        "export const AccountType = new CustomGraphQLObjectType({name: 'Account'});".to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);

    let ids = gql_ids(&result);
    assert!(ids.contains(&"gql:Query.account".to_owned()), "{ids:?}");
    assert!(!ids.contains(&"gql:Query.count".to_owned()), "{ids:?}");
    assert!(
      defines(
        &result,
        "src/schema/queries/account.js",
        "gql:Query.account"
      ),
      "DEFINES from the mixin file"
    );
    assert!(resolves(
      &result,
      "gql:Query.account",
      "fn:src/schema/queries/account.js#commonResolve"
    ));
    assert!(resolves(
      &result,
      "gql:Query.account",
      "fn:src/schema/queries/account.js#count.resolve"
    ));
  }

  #[test]
  fn graphql_js_export_default_mixin_inline_type_name() {
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/vcs')"),
      ),
      (
        "src/schema/queries/vcs.ts",
        r#"
import { queryMixin } from '../../helpers/crudSchemaMixins';

const commonResolve = (parent, args, context) => context;

export default queryMixin({
  type: new CustomGraphQLObjectType({name: 'vcs'}),
  commonResolve,
  extensions: {
    getRepositories: { resolve() { return []; } },
  },
});
"#
        .to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(has_node(&result, "gql:Query.vcs"), "{:?}", gql_ids(&result));
    assert!(resolves(
      &result,
      "gql:Query.vcs",
      "fn:src/schema/queries/vcs.ts#commonResolve"
    ));
    assert!(resolves(
      &result,
      "gql:Query.vcs",
      "fn:src/schema/queries/vcs.ts#getRepositories.resolve"
    ));
    assert_eq!(resolve_count(&result, "gql:Query.vcs"), 2);
  }

  #[test]
  fn graphql_js_custom_type_name_wins() {
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/user')"),
      ),
      (
        "src/schema/queries/user.js",
        r#"
const {UserType} = require('../../types/UserType');

module.exports = {
  ...queryMixin({
    type: UserType,
    customTypeName: 'dataProviders',
    commonResolve: (parent, args, context) => context,
  }),
};
"#
        .to_string(),
      ),
      (
        "src/types/UserType.ts",
        "export const UserType = new CustomGraphQLObjectType({name: 'User'});".to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(
      has_node(&result, "gql:Query.dataProviders"),
      "{:?}",
      gql_ids(&result)
    );
    assert!(
      !has_node(&result, "gql:Query.user"),
      "{:?}",
      gql_ids(&result)
    );
  }

  #[test]
  fn graphql_js_factory_type_name_fallback() {
    let factory = r#"
function mongooseSchemaToGraphQLType(name, model, options) {
  return new CustomGraphQLObjectType({name: capitalize(name), fields: {}});
}
module.exports = mongooseSchemaToGraphQLType;
module.exports.mongooseSchemaToGraphQLType = mongooseSchemaToGraphQLType;
"#
    .to_string();
    let mystery = r#"
function makeType(model) {
  return new GraphQLObjectType({name: 'Fixed', fields: {}});
}
module.exports = makeType;
"#
    .to_string();
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/order'), ...require('./queries/broken')"),
      ),
      ("src/helpers/factory.js", factory),
      ("src/helpers/mystery.js", mystery),
      (
        "src/types/OrderType.js",
        "const mongooseSchemaToGraphQLType = require('../helpers/factory');\nmodule.exports = mongooseSchemaToGraphQLType('Order', Order, {});".to_string(),
      ),
      (
        "src/types/BrokenType.js",
        "const makeType = require('../helpers/mystery');\nmodule.exports = makeType('Broken', Model);"
          .to_string(),
      ),
      (
        "src/schema/queries/order.js",
        "const OrderType = require('../../types/OrderType');\nmodule.exports = {...queryMixin({type: OrderType, commonResolve: () => ({})})};".to_string(),
      ),
      (
        "src/schema/queries/broken.js",
        "const BrokenType = require('../../types/BrokenType');\nmodule.exports = {...queryMixin({type: BrokenType, commonResolve: () => ({}), extensions: {leak: {resolve() {}}}})};"
          .to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    let ids = gql_ids(&result);
    assert!(ids.contains(&"gql:Query.order".to_owned()), "{ids:?}");
    // The guard did not prove the name: no root and no promoted extension.
    assert!(!ids.contains(&"gql:Query.broken".to_owned()), "{ids:?}");
    assert!(!ids.contains(&"gql:Query.leak".to_owned()), "{ids:?}");
  }

  #[test]
  fn graphql_js_type_name_via_export_star() {
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/account')"),
      ),
      (
        "src/schema/queries/account.js",
        "const {AccountType} = require('../../types/AccountType');\nmodule.exports = {...queryMixin({type: AccountType, commonResolve: () => ({})})};".to_string(),
      ),
      (
        "src/types/AccountType/index.ts",
        "export * from './query';".to_string(),
      ),
      (
        "src/types/AccountType/query.ts",
        "export const AccountType: T = new CustomGraphQLObjectType({name: 'Account'});".to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(
      has_node(&result, "gql:Query.account"),
      "{:?}",
      gql_ids(&result)
    );
  }

  #[test]
  fn graphql_js_unresolved_type_emits_no_node() {
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/mystery')"),
      ),
      (
        "src/schema/queries/mystery.js",
        "module.exports = {...queryMixin({type: mysteryFactory(), extensions: {leak: {resolve() {}}}})};"
          .to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(gql_ids(&result).is_empty(), "{:?}", gql_ids(&result));
    assert_eq!(resolve_count(&result, "gql:Query.leak"), 0);
  }

  #[test]
  fn graphql_js_common_resolve_shorthand() {
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/account')"),
      ),
      (
        "src/schema/queries/account.js",
        "const {AccountType} = require('../../types/AccountType');\nconst commonResolve = (parent, args, context) => context;\nmodule.exports = {...queryMixin({type: AccountType, commonResolve})};"
          .to_string(),
      ),
      (
        "src/types/AccountType.ts",
        "export const AccountType = new CustomGraphQLObjectType({name: 'Account'});".to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(resolves(
      &result,
      "gql:Query.account",
      "fn:src/schema/queries/account.js#commonResolve"
    ));
  }

  #[test]
  fn graphql_js_common_resolve_method_form() {
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/account')"),
      ),
      (
        "src/schema/queries/account.js",
        "const {AccountType} = require('../../types/AccountType');\nmodule.exports = {...queryMixin({type: AccountType, commonResolve(parent, args, context) { return context; }})};"
          .to_string(),
      ),
      (
        "src/types/AccountType.ts",
        "export const AccountType = new CustomGraphQLObjectType({name: 'Account'});".to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(resolves(
      &result,
      "gql:Query.account",
      "fn:src/schema/queries/account.js#commonResolve"
    ));
  }

  #[test]
  fn graphql_js_barrel_module_exports_require() {
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/dict')"),
      ),
      (
        "src/schema/queries/dict/index.js",
        "module.exports = require('./dict');".to_string(),
      ),
      (
        "src/schema/queries/dict/dict.js",
        "const {DictType} = require('../../../types/DictType');\nmodule.exports = {...queryMixin({type: DictType, commonResolve: () => ({})})};".to_string(),
      ),
      (
        "src/types/DictType.ts",
        "export const DictType = new CustomGraphQLObjectType({name: 'Dict'});".to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(
      has_node(&result, "gql:Query.dict"),
      "{:?}",
      gql_ids(&result)
    );
    assert!(defines(
      &result,
      "src/schema/queries/dict/dict.js",
      "gql:Query.dict"
    ));
  }

  #[test]
  fn graphql_js_barrel_export_star_and_named() {
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/fields')"),
      ),
      (
        "src/schema/queries/fields.ts",
        "export * from './all';\nexport {b} from './all';".to_string(),
      ),
      (
        "src/schema/queries/all.ts",
        "export default {\n  a: { resolve: () => 1 },\n  b: { resolve: () => 2 },\n};".to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    let ids = gql_ids(&result);
    assert!(ids.contains(&"gql:Query.a".to_owned()), "{ids:?}");
    assert!(ids.contains(&"gql:Query.b".to_owned()), "{ids:?}");
    // Duplicate routes still yield one node and one DEFINES edge.
    let nodes = ids.iter().filter(|id| *id == "gql:Query.b").count();
    assert_eq!(nodes, 1, "{ids:?}");
    assert_eq!(
      result
        .edges
        .iter()
        .filter(|edge| edge.kind == "DEFINES" && edge.src == "file:src/schema/queries/all.ts")
        .count(),
      2
    );
  }

  #[test]
  fn graphql_js_computed_enum_key() {
    let seed = vec![seed_fn(
      "fn:src/schema/subscriptions/job.ts#jobFilter",
      "jobFilter",
      "src/schema/subscriptions/job.ts",
    )];
    let files = [
      (
        "src/schema/index.js",
        subscription_root("...require('./subscriptions').default"),
      ),
      (
        "src/schema/subscriptions/index.ts",
        r#"
import { SUBSCRIPTIONS } from './enums';
import job from './job';

export default {
  [SUBSCRIPTIONS.JOB]: job,
};
"#
        .to_string(),
      ),
      (
        "src/schema/subscriptions/enums.ts",
        "export enum SUBSCRIPTIONS {\n  JOB = 'job',\n}".to_string(),
      ),
      (
        "src/schema/subscriptions/job.ts",
        r#"
import { withFilter } from 'graphql-subscriptions';

export const jobFilter = async (payload, args, context) => true;

export default {
  type: JobSubscription,
  subscribe: withFilter(
    () => iterator(),
    jobFilter,
  ),
};
"#
        .to_string(),
      ),
    ];
    let result = extract_files(&files, &seed);
    assert!(
      has_node(&result, "gql:Subscription.job"),
      "{:?}",
      gql_ids(&result)
    );
    let confidence = resolve_confidence(
      &result,
      "gql:Subscription.job",
      "fn:src/schema/subscriptions/job.ts#jobFilter",
    )
    .unwrap_or_else(|| panic!("no filter edge: {:?}", result.edges));
    assert!((confidence - 0.70).abs() < 0.01, "{confidence}");
  }

  #[test]
  fn graphql_js_computed_key_unresolved_skipped() {
    let files = [
      (
        "src/schema/index.js",
        subscription_root("...require('./subscriptions').default"),
      ),
      (
        "src/schema/subscriptions/index.ts",
        "export default {\n  [UNKNOWN.KEY]: something,\n};".to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(gql_ids(&result).is_empty(), "{:?}", gql_ids(&result));
  }

  #[test]
  fn graphql_js_subscribe_identifier() {
    let seed = vec![seed_fn(
      "fn:src/schema/subscriptions/counter.ts#counterIterator",
      "counterIterator",
      "src/schema/subscriptions/counter.ts",
    )];
    let files = [
      (
        "src/schema/index.js",
        subscription_root("...require('./subscriptions').default"),
      ),
      (
        "src/schema/subscriptions/index.ts",
        "import counter from './counter';\nexport default {counter};".to_string(),
      ),
      (
        "src/schema/subscriptions/counter.ts",
        "export default {type: CounterType, subscribe: counterIterator};".to_string(),
      ),
    ];
    let result = extract_files(&files, &seed);
    assert!(has_node(&result, "gql:Subscription.counter"));
    let confidence = resolve_confidence(
      &result,
      "gql:Subscription.counter",
      "fn:src/schema/subscriptions/counter.ts#counterIterator",
    )
    .unwrap_or_else(|| panic!("no edge: {:?}", result.edges));
    assert!((confidence - 0.90).abs() < 0.01, "{confidence}");
  }

  #[test]
  fn graphql_js_scope_option_is_root() {
    let files = [
      ("src/schema/index.js", query_root("...require('./queries/mda')")),
      (
        "src/schema/queries/mda.ts",
        "const {MetadataAggregatorInstanceType} = require('../../types/MetadataAggregatorInstanceType');\nexport default queryMixin({scope: 'mda', type: MetadataAggregatorInstanceType, commonResolve: () => ({})});"
          .to_string(),
      ),
      (
        "src/types/MetadataAggregatorInstanceType.ts",
        "export const MetadataAggregatorInstanceType = new CustomGraphQLObjectType({name: 'MetadataAggregatorInstance'});"
          .to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    let ids = gql_ids(&result);
    assert!(ids.contains(&"gql:Query.mda".to_owned()), "{ids:?}");
    assert!(
      !ids.contains(&"gql:Query.metadataAggregatorInstance".to_owned()),
      "{ids:?}"
    );
  }

  #[test]
  fn graphql_js_mutation_namespace_option_root() {
    let files = [
      (
        "src/schema/index.js",
        mutation_root("...require('./mutations/audienceQuery')"),
      ),
      (
        "src/schema/mutations/audienceQuery.js",
        "const {AudienceQueryType} = require('../../types/AudienceQueryType');\nmodule.exports = {...mutationsMixin({namespace: 'advertiser', type: AudienceQueryType, commonResolve: () => ({}), extensions: {archive: {resolve() {}}}})};"
          .to_string(),
      ),
      (
        "src/types/AudienceQueryType.ts",
        "export const AudienceQueryType = new CustomGraphQLObjectType({name: 'AudienceQuery'});"
          .to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    let ids = gql_ids(&result);
    assert!(
      ids.contains(&"gql:Mutation.audienceQuery".to_owned()),
      "{ids:?}"
    );
    assert!(!ids.contains(&"gql:Mutation.archive".to_owned()), "{ids:?}");
    assert!(resolves(
      &result,
      "gql:Mutation.audienceQuery",
      "fn:src/schema/mutations/audienceQuery.js#archive.resolve"
    ));
  }

  #[test]
  fn graphql_js_scope_on_mutation_is_not_a_root() {
    let files = [
      (
        "src/schema/index.js",
        mutation_root("...require('./mutations/audienceQuery')"),
      ),
      (
        "src/schema/mutations/audienceQuery.js",
        "const {AudienceQueryType} = require('../../types/AudienceQueryType');\nmodule.exports = {...mutationsMixin({scope: 'advertiser', type: AudienceQueryType, commonResolve: () => ({})})};"
          .to_string(),
      ),
      (
        "src/types/AudienceQueryType.ts",
        "export const AudienceQueryType = new CustomGraphQLObjectType({name: 'AudienceQuery'});"
          .to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    let ids = gql_ids(&result);
    assert!(
      ids.contains(&"gql:Mutation.audienceQuery".to_owned()),
      "{ids:?}"
    );
    assert!(
      !ids.contains(&"gql:Mutation.advertiser".to_owned()),
      "{ids:?}"
    );
  }

  #[test]
  fn graphql_js_mixin_helper_spread_is_not_namespace() {
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/any')"),
      ),
      (
        "src/schema/queries/any.js",
        "module.exports = {...queryArgumentsMixin('X', {})};".to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(gql_ids(&result).is_empty(), "{:?}", gql_ids(&result));
  }

  #[test]
  fn graphql_js_spec_file_ignored() {
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/x.spec')"),
      ),
      (
        "src/schema/queries/x.spec.js",
        "const {XType} = require('../../types/XType');\nmodule.exports = {...queryMixin({type: XType, commonResolve: () => ({})})};".to_string(),
      ),
      (
        "src/types/XType.ts",
        "export const XType = new CustomGraphQLObjectType({name: 'X'});".to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(gql_ids(&result).is_empty(), "{:?}", gql_ids(&result));
  }

  #[test]
  fn graphql_js_duplicate_namespace_merges_resolvers() {
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/a'), ...require('./queries/b')"),
      ),
      (
        "src/schema/queries/a.js",
        "const {XType} = require('../../types/XType');\nmodule.exports = {...queryMixin({type: XType, commonResolve: () => ({})})};".to_string(),
      ),
      (
        "src/schema/queries/b.js",
        "const {XType2} = require('../../types/XType2');\nmodule.exports = {...queryMixin({type: XType2, commonResolve: () => ({}), extensions: {two: {resolve() {}}}})};"
          .to_string(),
      ),
      (
        "src/types/XType.ts",
        "export const XType = new CustomGraphQLObjectType({name: 'X'});".to_string(),
      ),
      (
        "src/types/XType2.ts",
        "export const XType2 = new CustomGraphQLObjectType({name: 'X'});".to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert_eq!(resolve_count(&result, "gql:Query.x"), 3);
    assert!(defines(&result, "src/schema/queries/a.js", "gql:Query.x"));
    assert!(defines(&result, "src/schema/queries/b.js", "gql:Query.x"));
    assert!(resolves(
      &result,
      "gql:Query.x",
      "fn:src/schema/queries/b.js#two.resolve"
    ));
  }

  #[test]
  fn graphql_js_mixin_alias_attaches_extensions() {
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/activityLog')"),
      ),
      (
        "src/schema/queries/activityLog.js",
        r#"
const {ActivityLogType} = require('../../types/ActivityLogType');

const queries = queryMixin({
  type: ActivityLogType,
  commonResolve: (parent, args, context) => context,
  extensions: {
    count: { resolve() { return 1; } },
  },
});

module.exports = {
  activityLog: queries.activityLog,
};
"#
        .to_string(),
      ),
      (
        "src/types/ActivityLogType.ts",
        "export const ActivityLogType = new CustomGraphQLObjectType({name: 'ActivityLog'});"
          .to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(has_node(&result, "gql:Query.activityLog"));
    assert_eq!(resolve_count(&result, "gql:Query.activityLog"), 2);
    assert!(resolves(
      &result,
      "gql:Query.activityLog",
      "fn:src/schema/queries/activityLog.js#commonResolve"
    ));
    assert!(resolves(
      &result,
      "gql:Query.activityLog",
      "fn:src/schema/queries/activityLog.js#count.resolve"
    ));
  }

  #[test]
  fn graphql_js_barrel_cycle_terminates() {
    let files = [
      (
        "src/schema/index.js",
        query_root("...require('./queries/a')"),
      ),
      (
        "src/schema/queries/a/index.js",
        "module.exports = require('./b');".to_string(),
      ),
      (
        "src/schema/queries/a/b/index.js",
        "module.exports = require('../a');".to_string(),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(gql_ids(&result).is_empty(), "{:?}", gql_ids(&result));
  }

  #[test]
  fn apollo_resolvers_pair() {
    let seed = vec![seed_fn(
      "fn:src/resolvers.ts#listUsers",
      "listUsers",
      "src/resolvers.ts",
    )];
    let source = r#"
function listUsers() {}
const server = { resolvers: { Query: { users: listUsers } } };
"#;
    let result = extract_with_seed(&[("src/resolvers.ts", source)], &seed);
    assert!(resolves(
      &result,
      "gql:Query.users",
      "fn:src/resolvers.ts#listUsers"
    ));
  }

  #[test]
  fn apollo_resolvers_const() {
    let seed = vec![seed_fn(
      "fn:src/resolvers.ts#listUsers",
      "listUsers",
      "src/resolvers.ts",
    )];
    let source = r#"
function listUsers() {}
const resolvers = { Query: { users: listUsers } };
"#;
    let result = extract_with_seed(&[("src/resolvers.ts", source)], &seed);
    assert!(resolves(
      &result,
      "gql:Query.users",
      "fn:src/resolvers.ts#listUsers"
    ));
  }

  #[test]
  fn apollo_resolvers_skips_arrow() {
    let seed = vec![seed_fn(
      "fn:src/resolvers.ts#listUsers",
      "listUsers",
      "src/resolvers.ts",
    )];
    let source = r#"
function listUsers() {}
const resolvers = { Query: { users: () => {} } };
"#;
    let result = extract_with_seed(&[("src/resolvers.ts", source)], &seed);
    assert!(!result.edges.iter().any(|e| e.kind == "RESOLVES"));
  }

  #[test]
  fn apollo_resolvers_skips_type_map() {
    let seed = vec![seed_fn(
      "fn:src/resolvers.ts#name",
      "name",
      "src/resolvers.ts",
    )];
    let source = r#"
function name() {}
const resolvers = { User: { name } };
"#;
    let result = extract_with_seed(&[("src/resolvers.ts", source)], &seed);
    assert!(!result.nodes.iter().any(|n| n.kind == "gql"));
    assert!(!result.edges.iter().any(|e| e.kind == "RESOLVES"));
  }

  #[test]
  fn apollo_resolvers_skips_ambiguous_name() {
    let seed = vec![
      seed_fn("fn:src/a.ts#listUsers", "listUsers", "src/a.ts"),
      seed_fn("fn:src/b.ts#listUsers", "listUsers", "src/b.ts"),
    ];
    let source = r#"
const resolvers = { Query: { users: listUsers } };
"#;
    let result = extract_with_seed(
      &[
        ("src/a.ts", "export function listUsers() {}"),
        ("src/b.ts", "export function listUsers() {}"),
        ("src/resolvers.ts", source),
      ],
      &seed,
    );
    assert!(!result.edges.iter().any(|e| e.kind == "RESOLVES"));
  }

  #[test]
  fn skips_http_get() {
    let seed = vec![seed_fn(
      "fn:src/users.controller.ts#UsersController.create",
      "UsersController.create",
      "src/users.controller.ts",
    )];
    let source = r#"
@Controller('users')
export class UsersController {
  @Post()
  create() {}
}
"#;
    let result = extract_with_seed(&[("src/users.controller.ts", source)], &seed);
    assert!(result.edges.iter().all(|e| e.kind != "RESOLVES"));
    assert!(result.nodes.iter().all(|n| n.kind != "gql"));
  }

  #[test]
  fn skips_without_seed() {
    let source = r#"
@Resolver()
export class UsersResolver {
  @Query()
  users() {}
}
"#;
    let result = extract_with_seed(&[("src/users.resolver.ts", source)], &[]);
    assert!(result.edges.iter().all(|e| e.kind != "RESOLVES"));
  }

  #[test]
  fn schema_graphql_types() {
    let source = r#"
type User {
  user_id: ID
}

type Query {
  users: [User!]!
}
"#;
    let result = extract_with_seed(&[("schema.graphql", source)], &[]);
    assert!(result.nodes.iter().any(|n| n.id == "gql_type:User"));
    assert!(result.nodes.iter().any(|n| n.id == "gql:Query.users"));
    assert!(result.edges.iter().any(|e| {
      e.src == "file:schema.graphql" && e.dst == "gql:Query.users" && e.kind == "DEFINES"
    }));
  }

  // --- v0.10.2: nested operation fields + P-38 (ARCH §6.1) ---

  fn edge_confidence(result: &ExtractResult, src: &str, dst: &str, kind: &str) -> Option<f32> {
    result
      .edges
      .iter()
      .find(|edge| edge.kind == kind && edge.src == src && edge.dst == dst)
      .map(|edge| edge.confidence)
  }

  fn has_edge(result: &ExtractResult, src: &str, dst: &str, kind: &str) -> bool {
    edge_confidence(result, src, dst, kind).is_some()
  }

  fn node_count(result: &ExtractResult, id: &str) -> usize {
    result.nodes.iter().filter(|node| node.id == id).count()
  }

  /// Sorted `gql` ids strictly below `root`.
  fn children_of(result: &ExtractResult, root: &str) -> Vec<String> {
    let prefix = format!("{root}.");
    let mut ids: Vec<String> = result
      .nodes
      .iter()
      .filter(|node| node.kind == "gql" && node.id.starts_with(&prefix))
      .map(|node| node.id.clone())
      .collect();
    ids.sort();
    ids
  }

  fn type_decl(module: &str, name: &str) -> String {
    format!(
      "export const {module} = new CustomGraphQLObjectType({{name: '{name}', fields: {{}}}});"
    )
  }

  fn service_type(module: &str, name: &str, service: &str, spec: &str) -> String {
    format!(
      "import {service} from '{spec}';\nexport const {module} = new CustomGraphQLObjectType({{name: '{name}', fields: {{}}, service: {service}}});"
    )
  }

  fn schema_with(query: &str, mutation: &str) -> String {
    format!(
      "const {{GraphQLSchema, GraphQLObjectType}} = require('graphql');\nmodule.exports = new GraphQLSchema({{\n  query: new GraphQLObjectType({{name: 'Query', fields: {{{query}}}}}),\n  mutation: new GraphQLObjectType({{name: 'Mutation', fields: {{{mutation}}}}}),\n}});\n"
    )
  }

  #[test]
  fn nested_default_query_picks() {
    let files = vec![
      (
        "src/schema/index.js",
        query_root("...require('./queries/account')"),
      ),
      (
        "src/schema/queries/account.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {AccountType} = require('../types/AccountType');

module.exports = {
  ...queryMixin({type: AccountType}),
};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/AccountType.ts",
        type_decl("AccountType", "Account"),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert_eq!(
      children_of(&result, "gql:Query.account"),
      vec![
        "gql:Query.account.get".to_owned(),
        "gql:Query.account.list".to_owned(),
      ]
    );
    // The pick names are never roots of their own.
    assert!(
      !has_node(&result, "gql:Query.get"),
      "{:?}",
      gql_ids(&result)
    );
    assert!(
      !has_node(&result, "gql:Query.list"),
      "{:?}",
      gql_ids(&result)
    );
  }

  #[test]
  fn nested_explicit_picks_are_intersected() {
    let files = vec![
      (
        "src/schema/index.js",
        query_root("...require('./queries/a'), ...require('./queries/b')"),
      ),
      (
        "src/schema/queries/a.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {PanelType} = require('../types/PanelType');

module.exports = {...queryMixin({type: PanelType, pickedQueries: ['get', 'getPanelSize']})};
"#
        .to_owned(),
      ),
      (
        "src/schema/queries/b.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {DictType} = require('../types/DictType');

module.exports = {...queryMixin({type: DictType, pickedQueries: ['getDistinctByRegex']})};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/PanelType.ts",
        type_decl("PanelType", "Panel"),
      ),
      (
        "src/schema/types/DictType.ts",
        type_decl("DictType", "Dict"),
      ),
    ];
    let result = extract_files(&files, &[]);
    // `getPanelSize` is not a name the mixin creates: intersected away.
    assert_eq!(
      children_of(&result, "gql:Query.panel"),
      vec!["gql:Query.panel.get".to_owned()]
    );
    assert_eq!(
      children_of(&result, "gql:Query.dict"),
      vec!["gql:Query.dict.getDistinctByRegex".to_owned()]
    );
  }

  #[test]
  fn nested_unknown_pick_is_not_generated() {
    let files = vec![
      (
        "src/schema/index.js",
        query_root("...require('./queries/segment')"),
      ),
      (
        "src/schema/queries/segment.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {SegmentType} = require('../types/SegmentType');

const SOME_PICKS = process.env.PICKS;

module.exports = {
  ...queryMixin({
    type: SegmentType,
    pickedQueries: SOME_PICKS,
    extensions: {
      getPanelSize: {
        resolve() { return 0; },
      },
    },
  }),
};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/SegmentType.ts",
        type_decl("SegmentType", "Segment"),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert_eq!(
      children_of(&result, "gql:Query.segment"),
      vec!["gql:Query.segment.getPanelSize".to_owned()]
    );
    assert!(resolves(
      &result,
      "gql:Query.segment.getPanelSize",
      "fn:src/schema/queries/segment.js#getPanelSize.resolve"
    ));
  }

  #[test]
  fn nested_extension_overrides_generated() {
    let files = vec![
      (
        "src/schema/index.js",
        query_root("...require('./queries/account')"),
      ),
      (
        "src/schema/queries/account.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {AccountType} = require('../types/AccountType');

module.exports = {
  ...queryMixin({
    type: AccountType,
    extensions: {
      get: {
        resolve() { return 1; },
      },
    },
  }),
};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/AccountType.ts",
        type_decl("AccountType", "Account"),
      ),
    ];
    let result = extract_files(&files, &[]);
    // One node, generated position, extension resolver wins (ARCH §3.3).
    assert_eq!(node_count(&result, "gql:Query.account.get"), 1);
    assert_eq!(
      children_of(&result, "gql:Query.account"),
      vec![
        "gql:Query.account.get".to_owned(),
        "gql:Query.account.list".to_owned(),
      ]
    );
    assert!(resolves(
      &result,
      "gql:Query.account.get",
      "fn:src/schema/queries/account.js#get.resolve"
    ));
  }

  #[test]
  fn nested_mutation_namespace_wrapper() {
    let files = vec![
      (
        "src/schema/index.js",
        mutation_root("...require('./mutations/audience')"),
      ),
      (
        "src/schema/mutations/audience.js",
        r#"
const {mutationsMixin} = require('../../helpers/crudSchemaMixins');
const {AudienceQueryType} = require('../types/AudienceQueryType');

module.exports = {
  ...mutationsMixin({
    namespace: 'advertiser',
    type: AudienceQueryType,
    extensions: {
      archive: {resolve() { return true; }},
    },
  }),
};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/AudienceQueryType.ts",
        type_decl("AudienceQueryType", "AudienceQuery"),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(has_node(&result, "gql:Mutation.audienceQuery.advertiser"));
    assert!(has_node(
      &result,
      "gql:Mutation.audienceQuery.advertiser.create"
    ));
    assert!(has_edge(
      &result,
      "gql:Mutation.audienceQuery",
      "gql:Mutation.audienceQuery.advertiser",
      "CONTAINS"
    ));
    assert!(has_edge(
      &result,
      "gql:Mutation.audienceQuery.advertiser",
      "gql:Mutation.audienceQuery.advertiser.create",
      "CONTAINS"
    ));
    assert!(resolves(
      &result,
      "gql:Mutation.audienceQuery.advertiser.archive",
      "fn:src/schema/mutations/audience.js#archive.resolve"
    ));
    // 6 generated mutations + `archive`, all 4-segment.
    let leaves = children_of(&result, "gql:Mutation.audienceQuery.advertiser");
    assert_eq!(leaves.len(), 7, "{leaves:?}");
  }

  #[test]
  fn nested_query_scope_container() {
    let files = vec![
      (
        "src/schema/index.js",
        query_root("...require('./queries/mda')"),
      ),
      (
        "src/schema/queries/mda.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {MetadataAggregatorInstanceType} = require('../types/MetadataAggregatorInstanceType');

module.exports = {
  ...queryMixin({scope: 'mda', type: MetadataAggregatorInstanceType}),
};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/MetadataAggregatorInstanceType.ts",
        type_decl(
          "MetadataAggregatorInstanceType",
          "MetadataAggregatorInstance",
        ),
      ),
    ];
    let result = extract_files(&files, &[]);
    let ids = children_of(&result, "gql:Query.mda");
    assert_eq!(ids.len(), 3, "{ids:?}");
    assert!(ids.contains(&"gql:Query.mda.metadataAggregatorInstance".to_owned()));
    assert!(ids.contains(&"gql:Query.mda.metadataAggregatorInstance.get".to_owned()));
    assert!(ids.contains(&"gql:Query.mda.metadataAggregatorInstance.list".to_owned()));
  }

  #[test]
  fn nested_extension_spread_require() {
    let files = vec![
      (
        "src/schema/index.js",
        query_root("...require('./queries/order')"),
      ),
      (
        "src/schema/queries/order.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {OrderType} = require('../types/OrderType');

module.exports = {
  ...queryMixin({
    type: OrderType,
    extensions: {
      ...require('./r'),
    },
  }),
};
"#
        .to_owned(),
      ),
      (
        "src/schema/queries/r/index.js",
        "module.exports = require('./extra');\n".to_owned(),
      ),
      (
        "src/schema/queries/r/extra.js",
        "module.exports = {\n  calcReport: {resolve() { return 2; }},\n};\n".to_owned(),
      ),
      (
        "src/schema/types/OrderType.ts",
        type_decl("OrderType", "Order"),
      ),
    ];
    let result = extract_files(&files, &[]);
    // The spread field is defined by *its* module, not the mixin's file.
    assert!(defines(
      &result,
      "src/schema/queries/r/extra.js",
      "gql:Query.order.calcReport"
    ));
    assert!(resolves(
      &result,
      "gql:Query.order.calcReport",
      "fn:src/schema/queries/r/extra.js#calcReport.resolve"
    ));
  }

  #[test]
  fn nested_extension_spread_identifier() {
    let files = vec![
      (
        "src/schema/index.js",
        query_root("...require('./queries/broken')"),
      ),
      (
        "src/schema/queries/broken.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {BrokenType} = require('../types/BrokenType');

const extra = {
  stamp: {resolve() { return 3; }},
};

module.exports = {
  ...queryMixin({
    type: BrokenType,
    extensions: {
      safe: {resolve() { return 1; }},
      ...extra,
    },
  }),
};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/BrokenType.ts",
        type_decl("BrokenType", "Broken"),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert_eq!(
      children_of(&result, "gql:Query.broken"),
      vec![
        "gql:Query.broken.get".to_owned(),
        "gql:Query.broken.list".to_owned(),
        "gql:Query.broken.safe".to_owned(),
        "gql:Query.broken.stamp".to_owned(),
      ]
    );
    assert!(resolves(
      &result,
      "gql:Query.broken.stamp",
      "fn:src/schema/queries/broken.js#stamp.resolve"
    ));
  }

  #[test]
  fn nested_picks_identifier_emits_extensions_only() {
    let files = vec![
      (
        "src/schema/index.js",
        query_root("...require('./queries/segment')"),
      ),
      (
        "src/schema/queries/segment.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {SegmentType} = require('../types/SegmentType');

module.exports = {...queryMixin({type: SegmentType, pickedQueries: SOME_PICKS})};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/SegmentType.ts",
        type_decl("SegmentType", "Segment"),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(has_node(&result, "gql:Query.segment"));
    assert!(
      children_of(&result, "gql:Query.segment").is_empty(),
      "{:?}",
      gql_ids(&result)
    );
  }

  #[test]
  fn nested_namespace_non_literal_emits_root_only() {
    let files = vec![
      (
        "src/schema/index.js",
        mutation_root("...require('./mutations/loose')"),
      ),
      (
        "src/schema/mutations/loose.js",
        r#"
const {mutationsMixin} = require('../../helpers/crudSchemaMixins');
const {LooseType} = require('../types/LooseType');

const namespace = process.env.MUTATION_NAMESPACE;

module.exports = {...mutationsMixin({namespace, type: LooseType})};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/LooseType.ts",
        type_decl("LooseType", "Loose"),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(has_node(&result, "gql:Mutation.loose"));
    // No inner container: the leaves are `Mutation.loose.<name>`.
    let children = children_of(&result, "gql:Mutation.loose");
    assert_eq!(children.len(), 6, "{children:?}");
    assert!(
      children
        .iter()
        .all(|id| id.trim_start_matches("gql:").matches('.').count() == 2),
      "{children:?}"
    );
  }

  #[test]
  fn nested_alias_form_fields() {
    let files = vec![
      (
        "src/schema/index.js",
        query_root("...require('./queries/alias')"),
      ),
      (
        "src/schema/queries/alias.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {ActivityLogType} = require('../types/ActivityLogType');

const queries = queryMixin({
  type: ActivityLogType,
  extensions: {
    stamp: {resolve() { return 1; }},
  },
});

module.exports = {
  activityLog: queries.activityLog,
};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/ActivityLogType.ts",
        type_decl("ActivityLogType", "ActivityLog"),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert_eq!(
      children_of(&result, "gql:Query.activityLog"),
      vec![
        "gql:Query.activityLog.get".to_owned(),
        "gql:Query.activityLog.list".to_owned(),
        "gql:Query.activityLog.stamp".to_owned(),
      ]
    );
  }

  #[test]
  fn nested_duplicate_namespace_children_union() {
    let module = r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {AccountType} = require('../types/AccountType');

module.exports = {...queryMixin({type: AccountType})};
"#;
    let files = vec![
      (
        "src/schema/index.js",
        query_root("...require('./queries/a'), ...require('./queries/b')"),
      ),
      ("src/schema/queries/a.js", module.to_owned()),
      ("src/schema/queries/b.js", module.to_owned()),
      (
        "src/schema/types/AccountType.ts",
        type_decl("AccountType", "Account"),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert_eq!(
      children_of(&result, "gql:Query.account"),
      vec![
        "gql:Query.account.get".to_owned(),
        "gql:Query.account.list".to_owned(),
      ]
    );
    assert_eq!(node_count(&result, "gql:Query.account.get"), 1);
    for file in ["src/schema/queries/a.js", "src/schema/queries/b.js"] {
      assert!(
        defines(&result, file, "gql:Query.account"),
        "{file} must define the root"
      );
      assert!(
        defines(&result, file, "gql:Query.account.get"),
        "{file} must define the child"
      );
    }
  }

  #[test]
  fn p38_service_super_literal() {
    let files = vec![
      (
        "src/schema/index.js",
        schema_with(
          "...require('./queries/job')",
          "...require('./mutations/job')",
        ),
      ),
      (
        "src/schema/queries/job.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {JobType} = require('../types/JobType');

module.exports = {...queryMixin({type: JobType, pickedQueries: ['list', 'get']})};
"#
        .to_owned(),
      ),
      (
        "src/schema/mutations/job.js",
        r#"
const {mutationsMixin} = require('../../helpers/crudSchemaMixins');
const {JobType} = require('../types/JobType');

module.exports = {...mutationsMixin({type: JobType, pickedMutations: ['create']})};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/JobType.ts",
        service_type("JobType", "Job", "JobService", "../../services/JobService"),
      ),
      (
        "src/services/JobService.ts",
        r#"
class JobService {
  constructor() {
    super('Job');
  }

  async list(query) {
    return [];
  }
}
export default JobService;
"#
        .to_owned(),
      ),
    ];
    let result = extract_files(&files, &[]);
    let reads = edge_confidence(&result, "gql:Query.job.list", "collection:Job", "READS")
      .unwrap_or_else(|| panic!("no READS: {:?}", result.edges));
    assert!((reads - 0.85).abs() < 0.01, "{reads}");
    assert!(has_edge(
      &result,
      "gql:Query.job.get",
      "collection:Job",
      "READS"
    ));
    assert!(has_edge(
      &result,
      "gql:Mutation.job.create",
      "collection:Job",
      "WRITES"
    ));
    // No seed: an inherited method is never attributed to the leaf.
    assert_eq!(resolve_count(&result, "gql:Query.job.list"), 0);
  }

  #[test]
  fn p38_service_model_name() {
    let files = vec![
      (
        "src/schema/index.js",
        query_root("...require('./queries/user')"),
      ),
      (
        "src/schema/queries/user.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {UserType} = require('../types/UserType');

module.exports = {...queryMixin({type: UserType})};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/UserType.ts",
        service_type(
          "UserType",
          "User",
          "UserService",
          "../../services/UserService",
        ),
      ),
      (
        "src/services/UserService.js",
        r#"
const User = require('../models/User');

class UserService {
  constructor() {
    super(User.modelName);
  }
}
module.exports = UserService;
"#
        .to_owned(),
      ),
      (
        "src/models/User.js",
        "const User = mongoose.model('User', {});\nmodule.exports = User;\n".to_owned(),
      ),
    ];
    let result = extract_files(&files, &[]);
    let reads = edge_confidence(&result, "gql:Query.user.list", "collection:User", "READS")
      .unwrap_or_else(|| panic!("no READS: {:?}", result.edges));
    assert!((reads - 0.75).abs() < 0.01, "{reads}");
  }

  #[test]
  fn p38_factory_model_name() {
    let helper = r#"
function makeType(name, model) {
  return new CustomGraphQLObjectType({name: String(name), fields: {}});
}
module.exports = makeType;
"#;
    let files = vec![
      (
        "src/schema/index.js",
        query_root(
          "...require('./queries/order'), ...require('./queries/invoice'), ...require('./queries/wrong')",
        ),
      ),
      (
        "src/schema/queries/order.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const OrderType = require('../types/OrderType');

module.exports = {...queryMixin({type: OrderType})};
"#
        .to_owned(),
      ),
      (
        "src/schema/queries/invoice.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const InvoiceType = require('../types/InvoiceType');

module.exports = {...queryMixin({type: InvoiceType})};
"#
        .to_owned(),
      ),
      (
        "src/schema/queries/wrong.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const WrongType = require('../types/WrongType');

module.exports = {...queryMixin({type: WrongType})};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/OrderType.js",
        r#"
const makeType = require('../../helpers/makeType');
const {Order} = require('../../models');
const Type = makeType('Order', Order, {});
module.exports = Type;
"#
        .to_owned(),
      ),
      (
        "src/schema/types/InvoiceType.js",
        r#"
const makeType = require('../../helpers/makeType');
const invoiceModel = require('../../models/Invoice');
const Type = makeType('Invoice', invoiceModel, {});
module.exports = Type;
"#
        .to_owned(),
      ),
      (
        "src/schema/types/WrongType.js",
        r#"
const makeType = require('../../helpers/makeType');
const {Order} = require('../../models');
const Type = makeType('Wrong', Order, {});
module.exports = Type;
"#
        .to_owned(),
      ),
      ("src/helpers/makeType.js", helper.to_owned()),
      (
        "src/models/index.js",
        "module.exports = {Order: require('./Order')};\n".to_owned(),
      ),
      (
        "src/models/Order.js",
        "const Order = mongoose.model('Order', {});\nmodule.exports = Order;\n".to_owned(),
      ),
      (
        "src/models/Invoice.js",
        "module.exports = mongoose.model('Invoice', {});\n".to_owned(),
      ),
    ];
    let result = extract_files(&files, &[]);
    // Rule 4: the imported property name equals the proven type name.
    let named = edge_confidence(&result, "gql:Query.order.list", "collection:Order", "READS")
      .unwrap_or_else(|| panic!("no named READS: {:?}", result.edges));
    assert!((named - 0.85).abs() < 0.01, "{named}");
    // Rule 5: the model argument resolves to a model module literal.
    let literal = edge_confidence(
      &result,
      "gql:Query.invoice.list",
      "collection:Invoice",
      "READS",
    )
    .unwrap_or_else(|| panic!("no literal READS: {:?}", result.edges));
    assert!((literal - 0.80).abs() < 0.01, "{literal}");
    // Mismatch: no proof, no edge.
    assert!(result.edges.iter().all(|edge| {
      !edge.src.starts_with("gql:Query.wrong.") || !matches!(edge.kind.as_str(), "READS" | "WRITES")
    }));
  }

  #[test]
  fn p38_unproven_service_no_data_edge() {
    let files = vec![
      (
        "src/schema/index.js",
        query_root("...require('./queries/anonymous')"),
      ),
      (
        "src/schema/queries/anonymous.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {AnonymousType} = require('../types/AnonymousType');

module.exports = {...queryMixin({type: AnonymousType})};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/AnonymousType.ts",
        service_type(
          "AnonymousType",
          "Anonymous",
          "AnonymousService",
          "../../services/AnonymousService",
        ),
      ),
      (
        "src/services/AnonymousService.js",
        r#"
class AnonymousService {
  constructor(contextQuery) {
    this.contextQuery = contextQuery;
  }
}
module.exports = AnonymousService;
"#
        .to_owned(),
      ),
    ];
    let result = extract_files(&files, &[]);
    assert!(has_node(&result, "gql:Query.anonymous.list"));
    assert!(result
      .edges
      .iter()
      .all(|edge| !matches!(edge.kind.as_str(), "READS" | "WRITES")));
  }

  #[test]
  fn p38_declared_method_gets_resolves() {
    let seed = vec![seed_fn(
      "fn:src/services/JobService.ts#JobService.list",
      "JobService.list",
      "src/services/JobService.ts",
    )];
    let files = vec![
      (
        "src/schema/index.js",
        schema_with(
          "...require('./queries/job')",
          "...require('./mutations/job')",
        ),
      ),
      (
        "src/schema/queries/job.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {JobType} = require('../types/JobType');

module.exports = {...queryMixin({type: JobType, pickedQueries: ['list', 'get']})};
"#
        .to_owned(),
      ),
      (
        "src/schema/mutations/job.js",
        r#"
const {mutationsMixin} = require('../../helpers/crudSchemaMixins');
const {JobType} = require('../types/JobType');

module.exports = {...mutationsMixin({type: JobType, pickedMutations: ['create']})};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/JobType.ts",
        service_type("JobType", "Job", "JobService", "../../services/JobService"),
      ),
      (
        "src/services/JobService.ts",
        r#"
class JobService {
  constructor() {
    super('Job');
  }

  async list(query) {
    return [];
  }
}
export default JobService;
"#
        .to_owned(),
      ),
    ];
    let result = extract_files(&files, &seed);
    let confidence = edge_confidence(
      &result,
      "gql:Query.job.list",
      "fn:src/services/JobService.ts#JobService.list",
      "RESOLVES",
    )
    .unwrap_or_else(|| panic!("no service RESOLVES: {:?}", result.edges));
    assert!((confidence - 0.85).abs() < 0.01, "{confidence}");
    // `get`/`create` are inherited from CrudService: data only, no RESOLVES.
    assert_eq!(resolve_count(&result, "gql:Query.job.get"), 0);
    assert_eq!(resolve_count(&result, "gql:Mutation.job.create"), 0);
  }

  /// D-4: a shared inherited method is never a `RESOLVES` target, even when the
  /// shared `fn` exists in the graph. The leaf points at the *declaring* class
  /// only (`JobService.list`), otherwise it stays data-only.
  #[test]
  fn p38_shared_crud_methods_are_never_resolve_targets() {
    let seed = vec![
      seed_fn(
        "fn:src/services/JobService.ts#JobService.list",
        "JobService.list",
        "src/services/JobService.ts",
      ),
      seed_fn(
        "fn:src/services/crud/CrudService.ts#CrudService.get",
        "CrudService.get",
        "src/services/crud/CrudService.ts",
      ),
      seed_fn(
        "fn:src/services/crud/CrudService.ts#CrudService.list",
        "CrudService.list",
        "src/services/crud/CrudService.ts",
      ),
    ];
    let files = vec![
      (
        "src/schema/index.js",
        schema_with(
          "...require('./queries/job')",
          "...require('./mutations/job')",
        ),
      ),
      (
        "src/schema/queries/job.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {JobType} = require('../types/JobType');

module.exports = {...queryMixin({type: JobType, pickedQueries: ['list', 'get']})};
"#
        .to_owned(),
      ),
      (
        "src/schema/mutations/job.js",
        r#"
const {mutationsMixin} = require('../../helpers/crudSchemaMixins');
const {JobType} = require('../types/JobType');

module.exports = {...mutationsMixin({type: JobType, pickedMutations: ['create']})};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/JobType.ts",
        service_type("JobType", "Job", "JobService", "../../services/JobService"),
      ),
      (
        "src/services/JobService.ts",
        r#"
class JobService {
  constructor() {
    super('Job');
  }

  async list(query) {
    return [];
  }
}
export default JobService;
"#
        .to_owned(),
      ),
    ];
    let result = extract_files(&files, &seed);
    assert!(has_edge(
      &result,
      "gql:Query.job.list",
      "fn:src/services/JobService.ts#JobService.list",
      "RESOLVES"
    ));
    // `get` is inherited from the shared CrudService: no RESOLVES at all.
    assert_eq!(resolve_count(&result, "gql:Query.job.get"), 0);
    assert!(
      !result.edges.iter().any(|edge| {
        edge.kind == "RESOLVES" && edge.dst.starts_with("fn:src/services/crud/CrudService.ts#")
      }),
      "a shared inherited method became a RESOLVES target: {:?}",
      result.edges
    );
  }

  #[test]
  fn contains_direction_and_confidence() {
    let files = vec![
      (
        "src/schema/index.js",
        query_root("...require('./queries/account')"),
      ),
      (
        "src/schema/queries/account.js",
        r#"
const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {AccountType} = require('../types/AccountType');

module.exports = {...queryMixin({type: AccountType})};
"#
        .to_owned(),
      ),
      (
        "src/schema/types/AccountType.ts",
        type_decl("AccountType", "Account"),
      ),
    ];
    let result = extract_files(&files, &[]);
    let edge = result
      .edges
      .iter()
      .find(|edge| {
        edge.kind == "CONTAINS"
          && edge.src == "gql:Query.account"
          && edge.dst == "gql:Query.account.get"
      })
      .unwrap_or_else(|| panic!("no CONTAINS: {:?}", result.edges));
    assert!((edge.confidence - 0.90).abs() < 0.01, "{}", edge.confidence);
    assert_eq!(
      edge.source_path.as_deref(),
      Some("src/schema/queries/account.js")
    );
    assert!(edge.source_line.is_some());
    // Parent → child only.
    assert!(!has_edge(
      &result,
      "gql:Query.account.get",
      "gql:Query.account",
      "CONTAINS"
    ));
  }
}
