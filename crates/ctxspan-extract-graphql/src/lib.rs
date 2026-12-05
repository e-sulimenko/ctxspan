mod apollo;
mod graphql_js;
mod parse;
mod schema;

use std::collections::{HashMap, HashSet};
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::apollo::extract_apollo_resolvers;
use crate::graphql_js::{
  collect_exported_fields, collect_local_objects, collect_roots, GraphqlJsOutput,
};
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

    // graphql-js programmatic schema: field modules first, then GraphQLObjectType roots.
    let mut exported = HashMap::new();
    for (file_path, source, tree) in &parsed {
      let locals = collect_local_objects(tree.root_node(), source);
      collect_exported_fields(tree.root_node(), source, file_path, &locals, &mut exported);
    }
    let indexed_files: HashSet<String> = ctx
      .files
      .iter()
      .map(|p| p.to_string_lossy().replace('\\', "/"))
      .collect();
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
        &exported,
        &indexed_files,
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
  let qualifier = format!("{op_type}.{op_name}");
  let gql_id = format!("gql:{qualifier}");
  if !nodes.iter().any(|n| n.id == gql_id) {
    nodes.push(Node {
      id: gql_id.clone(),
      kind: "gql".to_owned(),
      name: Some(qualifier),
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
  edges.push(Edge::new(gql_id, fn_id, "RESOLVES", CONFIDENCE).observed(file_path, line));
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
}
