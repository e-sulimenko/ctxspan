mod parse;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::parse::{is_ts_file, parse_source, resolve_module_file, resolve_relative_module};

pub const CONFIDENCE: f32 = 0.90;
const MAX_MOUNT_DEPTH: usize = 8;

const HTTP_METHODS: &[(&str, &str)] = &[
  ("get", "GET"),
  ("post", "POST"),
  ("put", "PUT"),
  ("delete", "DELETE"),
  ("patch", "PATCH"),
];

#[derive(Debug, Default, Clone, Copy)]
pub struct ExpressRoutesExtractor;

impl Extractor for ExpressRoutesExtractor {
  fn name(&self) -> &str {
    "express-routes"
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
    let indexed_files = ctx.files.clone();

    let mut all_facts = Vec::new();
    for relative in &ctx.files {
      if !is_ts_file(relative) {
        continue;
      }
      let absolute = repo_root.join(relative);
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let tree = parse_source(&source, &file_path)?;
      let mut facts = FileFacts {
        file_path: file_path.clone(),
        ..FileFacts::default()
      };
      collect_facts(
        tree.root_node(),
        &source,
        &file_path,
        &indexed_files,
        &mut facts,
      );
      all_facts.push(facts);
    }

    let facts_by_file: HashMap<String, FileFacts> = all_facts
      .iter()
      .map(|f| (f.file_path.clone(), f.clone()))
      .collect();

    let incoming = mount_incoming(&all_facts, &facts_by_file);

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for facts in &all_facts {
      for route in &facts.routes {
        let Some(fn_id) = resolver.resolve_handler(facts, &route.handler) else {
          continue;
        };
        let paths = mounted_route_paths(
          &route.object,
          &facts.file_path,
          &route.path,
          &facts_by_file,
          &incoming,
        );
        for path in paths {
          push_route(
            &mut nodes,
            &mut edges,
            &route.method,
            &path,
            &fn_id,
            &facts.file_path,
            route.line,
          );
        }
      }
    }

    Ok(ExtractResult { nodes, edges })
  }
}

struct HandlerResolver {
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

  fn resolve_handler(&self, facts: &FileFacts, handler: &str) -> Option<String> {
    if let Some((object, method)) = handler.split_once('.') {
      if let Some(target) = facts.default_imports.get(object) {
        if let Some(id) = self.by_path_name.get(&(target.clone(), method.to_owned())) {
          return Some(id.clone());
        }
      }
    }
    self.resolve(&facts.file_path, handler)
  }

  fn resolve(&self, file_path: &str, handler: &str) -> Option<String> {
    if let Some(id) = self
      .by_path_name
      .get(&(file_path.to_owned(), handler.to_owned()))
    {
      return Some(id.clone());
    }
    let matches = self.by_name.get(handler)?;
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct RouterKey {
  file: String,
  ident: String,
}

#[derive(Debug, Clone, Default)]
struct FileFacts {
  file_path: String,
  router_idents: HashSet<String>,
  default_export: Option<String>,
  default_imports: HashMap<String, String>,
  routes: Vec<PendingRoute>,
  mounts: Vec<(String, String, String)>,
}

#[derive(Debug, Clone)]
struct PendingRoute {
  object: String,
  method: String,
  path: String,
  handler: String,
  line: u32,
}

fn collect_facts(
  node: TsNode,
  source: &str,
  file_path: &str,
  indexed_files: &[PathBuf],
  facts: &mut FileFacts,
) {
  if let Some(ident) = parse_router_binding(node, source) {
    facts.router_idents.insert(ident);
  }
  if let Some(ident) = parse_export_default_ident(node, source) {
    facts.default_export = Some(ident);
  }
  if let Some((ident, specifier)) = parse_default_import(node, source) {
    if let Some(module_path) = resolve_relative_module(file_path, &specifier) {
      if let Some(target) = resolve_module_file(&module_path, indexed_files) {
        facts.default_imports.insert(ident, target);
      }
    }
  }
  if let Some((ident, specifier)) = parse_require_binding(node, source) {
    if let Some(module_path) = resolve_relative_module(file_path, &specifier) {
      if let Some(target) = resolve_module_file(&module_path, indexed_files) {
        facts.default_imports.insert(ident, target);
      }
    }
  }
  if let Some(route) = parse_route_call(node, source) {
    facts.routes.push(route);
  }
  if let Some(mount) = parse_mount_call(node, source) {
    facts.mounts.push(mount);
  }

  for i in 0..node.named_child_count() {
    collect_facts(
      node.named_child(i).unwrap(),
      source,
      file_path,
      indexed_files,
      facts,
    );
  }
}

fn resolve_router(
  facts_by_file: &HashMap<String, FileFacts>,
  file_path: &str,
  ident: &str,
) -> Option<RouterKey> {
  let facts = facts_by_file.get(file_path)?;
  if facts.router_idents.contains(ident) {
    return Some(RouterKey {
      file: file_path.to_owned(),
      ident: ident.to_owned(),
    });
  }
  let target = facts.default_imports.get(ident)?;
  let target_facts = facts_by_file.get(target)?;
  let exported = target_facts.default_export.as_ref()?;
  if !target_facts.router_idents.contains(exported) {
    return None;
  }
  Some(RouterKey {
    file: target.clone(),
    ident: exported.clone(),
  })
}

fn mount_incoming(
  all_facts: &[FileFacts],
  facts_by_file: &HashMap<String, FileFacts>,
) -> HashMap<RouterKey, Vec<(Option<RouterKey>, String)>> {
  let mut incoming: HashMap<RouterKey, Vec<(Option<RouterKey>, String)>> = HashMap::new();
  for facts in all_facts {
    for (parent_ident, prefix, child_ident) in &facts.mounts {
      let Some(child) = resolve_router(facts_by_file, &facts.file_path, child_ident) else {
        continue;
      };
      let parent = resolve_router(facts_by_file, &facts.file_path, parent_ident);
      incoming
        .entry(child)
        .or_default()
        .push((parent, prefix.clone()));
    }
  }
  incoming
}

fn prefixes_for(
  key: &RouterKey,
  incoming: &HashMap<RouterKey, Vec<(Option<RouterKey>, String)>>,
  visiting: &mut HashSet<RouterKey>,
  depth: usize,
) -> Vec<String> {
  if depth > MAX_MOUNT_DEPTH {
    return vec![String::new()];
  }
  let Some(parents) = incoming.get(key) else {
    return vec![String::new()];
  };
  if parents.is_empty() {
    return vec![String::new()];
  }
  if !visiting.insert(key.clone()) {
    return vec![String::new()];
  }
  let mut out = Vec::new();
  for (parent, prefix) in parents {
    match parent {
      None => out.push(join_http_path(&[prefix])),
      Some(p) => {
        for pre in prefixes_for(p, incoming, visiting, depth + 1) {
          out.push(join_http_path(&[&pre, prefix]));
        }
      }
    }
  }
  visiting.remove(key);
  if out.is_empty() {
    vec![String::new()]
  } else {
    out
  }
}

fn join_http_path(parts: &[&str]) -> String {
  let mut segs = Vec::new();
  for part in parts {
    for seg in part.split('/') {
      if !seg.is_empty() {
        segs.push(seg);
      }
    }
  }
  if segs.is_empty() {
    "/".to_owned()
  } else {
    format!("/{}", segs.join("/"))
  }
}

fn mounted_route_paths(
  object_ident: &str,
  file_path: &str,
  route_path: &str,
  facts_by_file: &HashMap<String, FileFacts>,
  incoming: &HashMap<RouterKey, Vec<(Option<RouterKey>, String)>>,
) -> Vec<String> {
  let Some(key) = resolve_router(facts_by_file, file_path, object_ident) else {
    return vec![route_path.to_owned()];
  };
  prefixes_for(&key, incoming, &mut HashSet::new(), 0)
    .into_iter()
    .map(|pre| join_http_path(&[&pre, route_path]))
    .collect()
}

fn parse_router_binding(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "variable_declarator" {
    return None;
  }
  let name = node.child_by_field_name("name")?;
  if name.kind() != "identifier" {
    return None;
  }
  let value = node.child_by_field_name("value")?;
  if !is_router_factory(value, source) {
    return None;
  }
  Some(node_text(name, source))
}

fn is_router_factory(node: TsNode, source: &str) -> bool {
  if node.kind() != "call_expression" {
    return false;
  }
  let Some(function) = node.child_by_field_name("function") else {
    return false;
  };
  match function.kind() {
    "identifier" => node_text(function, source) == "Router",
    "member_expression" => function
      .child_by_field_name("property")
      .is_some_and(|p| node_text(p, source) == "Router"),
    _ => false,
  }
}

fn parse_export_default_ident(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "export_statement" {
    return None;
  }
  let mut saw_default = false;
  let mut ident = None;
  let mut cursor = node.walk();
  for child in node.children(&mut cursor) {
    let kind = child.kind();
    let text = node_text(child, source);
    if kind == "default" || text == "default" {
      saw_default = true;
    } else if kind == "identifier" {
      ident = Some(text);
    }
  }
  if saw_default {
    ident
  } else {
    None
  }
}

fn parse_default_import(node: TsNode, source: &str) -> Option<(String, String)> {
  if node.kind() != "import_statement" {
    return None;
  }
  let source_node = node.child_by_field_name("source")?;
  let specifier = string_literal_text(source_node, source)?;
  let clause = node.named_child(0)?;
  let ident_node = match clause.kind() {
    "identifier" => clause,
    "import_clause" => {
      let inner = clause.named_child(0)?;
      if inner.kind() != "identifier" {
        return None;
      }
      inner
    }
    _ => return None,
  };
  Some((node_text(ident_node, source), specifier))
}

fn parse_require_binding(node: TsNode, source: &str) -> Option<(String, String)> {
  if node.kind() != "variable_declarator" {
    return None;
  }
  let name = node.child_by_field_name("name")?;
  if name.kind() != "identifier" {
    return None;
  }
  let value = node.child_by_field_name("value")?;
  if value.kind() != "call_expression" {
    return None;
  }
  let function = value.child_by_field_name("function")?;
  if function.kind() != "identifier" || node_text(function, source) != "require" {
    return None;
  }
  let first = value.child_by_field_name("arguments")?.named_child(0)?;
  let specifier = string_literal_text(first, source)?;
  Some((node_text(name, source), specifier))
}

fn parse_mount_call(node: TsNode, source: &str) -> Option<(String, String, String)> {
  if node.kind() != "call_expression" {
    return None;
  }
  let function = node.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let property = function.child_by_field_name("property")?;
  if node_text(property, source) != "use" {
    return None;
  }
  let object = function.child_by_field_name("object")?;
  if object.kind() != "identifier" {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  let path = route_path_literal(args.named_child(0)?, source)?;
  let child = args.named_child(1)?;
  if child.kind() != "identifier" {
    return None;
  }
  Some((node_text(object, source), path, node_text(child, source)))
}

fn parse_route_call(node: TsNode, source: &str) -> Option<PendingRoute> {
  if node.kind() != "call_expression" {
    return None;
  }
  let function = node.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let property = function.child_by_field_name("property")?;
  let method = http_method(&node_text(property, source))?;
  let object_ident = call_object_ident(function, source)?;
  let args_node = node.child_by_field_name("arguments")?;
  let first = args_node.named_child(0)?;

  let (path, handler, line) = if let Some(path) = route_path_literal(first, source) {
    let handler = last_handler_after(args_node, 1, source)?;
    (path, handler, line_number(first.start_position().row))
  } else {
    let object = function.child_by_field_name("object")?;
    let (path, line) = route_path_from_chain(object, source)?;
    let handler = last_handler_after(args_node, 0, source)?;
    (path, handler, line)
  };

  Some(PendingRoute {
    object: object_ident,
    method,
    path,
    handler,
    line,
  })
}

fn call_object_ident(function: TsNode, source: &str) -> Option<String> {
  let mut node = function.child_by_field_name("object")?;
  loop {
    match node.kind() {
      "identifier" => return Some(node_text(node, source)),
      "member_expression" => {
        node = node.child_by_field_name("object")?;
      }
      "call_expression" => {
        let inner = node.child_by_field_name("function")?;
        if inner.kind() == "member_expression" {
          node = inner.child_by_field_name("object")?;
          continue;
        }
        return None;
      }
      _ => return None,
    }
  }
}

fn route_path_from_chain(mut node: TsNode, source: &str) -> Option<(String, u32)> {
  loop {
    match node.kind() {
      "call_expression" => {
        let function = node.child_by_field_name("function")?;
        if function.kind() == "member_expression" {
          let property = function.child_by_field_name("property")?;
          if node_text(property, source) == "route" {
            let first = node.child_by_field_name("arguments")?.named_child(0)?;
            let path = route_path_literal(first, source)?;
            return Some((path, line_number(first.start_position().row)));
          }
          node = function.child_by_field_name("object")?;
          continue;
        }
        return None;
      }
      "member_expression" => {
        node = node.child_by_field_name("object")?;
      }
      _ => return None,
    }
  }
}

fn http_method(name: &str) -> Option<String> {
  HTTP_METHODS
    .iter()
    .find(|(ident, _)| *ident == name)
    .map(|(_, method)| (*method).to_owned())
}

fn last_handler_after(args: TsNode, start: usize, source: &str) -> Option<String> {
  let count = args.named_child_count();
  if start >= count {
    return None;
  }
  (start..count)
    .rev()
    .filter_map(|i| args.named_child(i))
    .find_map(|n| handler_name(n, source))
}

fn handler_name(node: TsNode, source: &str) -> Option<String> {
  match node.kind() {
    "identifier" => Some(node_text(node, source)),
    "member_expression" => class_method_name(node, source),
    "call_expression" => {
      let args = node.child_by_field_name("arguments")?;
      if args.named_child_count() != 1 {
        return None;
      }
      let inner = args.named_child(0)?;
      class_method_name(inner, source)
    }
    _ => None,
  }
}

fn class_method_name(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "member_expression" {
    return None;
  }
  let object = node.child_by_field_name("object")?;
  if object.kind() != "identifier" {
    return None;
  }
  let property = node.child_by_field_name("property")?;
  Some(format!(
    "{}.{}",
    node_text(object, source),
    node_text(property, source)
  ))
}

fn route_path_literal(node: TsNode, source: &str) -> Option<String> {
  let path = string_literal_text(node, source)?;
  if path.starts_with('/') {
    Some(path)
  } else {
    None
  }
}

fn push_route(
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
  method: &str,
  path: &str,
  fn_id: &str,
  file_path: &str,
  line: u32,
) {
  let qualifier = format!("{method} {path}");
  let route_id = format!("route:{qualifier}");
  if !nodes.iter().any(|n| n.id == route_id) {
    nodes.push(Node {
      id: route_id.clone(),
      kind: "route".to_owned(),
      name: Some(qualifier),
      path: Some(file_path.to_owned()),
      line: Some(line),
    });
  }
  if edges
    .iter()
    .any(|e| e.src == route_id && e.dst == fn_id && e.kind == "HANDLES")
  {
    return;
  }
  edges.push(Edge::new(route_id, fn_id, "HANDLES", CONFIDENCE).observed(file_path, line));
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

  fn extract_with_seed(files: &[(&str, &str)], seed: &[Node]) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-express-extract-{}-{}",
      std::process::id(),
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
    let result = ExpressRoutesExtractor.extract(&ctx).unwrap();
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

  fn handles(result: &ExtractResult, route: &str, fn_id: &str) -> bool {
    result
      .edges
      .iter()
      .any(|e| e.kind == "HANDLES" && e.src == route && e.dst == fn_id && e.confidence >= 0.85)
  }

  #[test]
  fn app_get_and_post() {
    let seed = vec![
      seed_fn("fn:src/routes.ts#getUsers", "getUsers", "src/routes.ts"),
      seed_fn("fn:src/routes.ts#createUser", "createUser", "src/routes.ts"),
    ];
    let source = r#"
export function getUsers() {}
export function createUser() {}
export function mount(app) {
  app.get('/users', getUsers);
  app.post('/users', createUser);
}
"#;
    let result = extract_with_seed(&[("src/routes.ts", source)], &seed);
    let route = result
      .nodes
      .iter()
      .find(|n| n.id == "route:GET /users")
      .expect("route");
    assert_eq!(route.line, Some(5));
    let handles_users = result
      .edges
      .iter()
      .find(|e| e.kind == "HANDLES" && e.src == "route:GET /users")
      .expect("HANDLES");
    assert_eq!(handles_users.source_line, Some(5));
    assert_eq!(handles_users.source_path.as_deref(), Some("src/routes.ts"));
    assert!(handles(
      &result,
      "route:GET /users",
      "fn:src/routes.ts#getUsers"
    ));
    assert!(handles(
      &result,
      "route:POST /users",
      "fn:src/routes.ts#createUser"
    ));
  }

  #[test]
  fn router_with_param_and_middleware() {
    let seed = vec![seed_fn(
      "fn:src/users.ts#getUser",
      "getUser",
      "src/users.ts",
    )];
    let source = r#"
export function getUser() {}
export function routes(router) {
  router.get('/users/:id', auth, getUser);
}
"#;
    let result = extract_with_seed(&[("src/users.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:GET /users/:id",
      "fn:src/users.ts#getUser"
    ));
  }

  #[test]
  fn chained_route_get() {
    let seed = vec![seed_fn(
      "fn:src/app.ts#listUsers",
      "listUsers",
      "src/app.ts",
    )];
    let source = r#"
export function listUsers() {}
export function mount(router) {
  router.route('/users').get(listUsers);
}
"#;
    let result = extract_with_seed(&[("src/app.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:GET /users",
      "fn:src/app.ts#listUsers"
    ));
  }

  #[test]
  fn unique_name_from_other_file() {
    let seed = vec![seed_fn(
      "fn:src/handlers.ts#createUser",
      "createUser",
      "src/handlers.ts",
    )];
    let result = extract_with_seed(
      &[(
        "src/app.ts",
        "export function mount(app) { app.post('/api/users', createUser); }",
      )],
      &seed,
    );
    assert!(handles(
      &result,
      "route:POST /api/users",
      "fn:src/handlers.ts#createUser"
    ));
  }

  #[test]
  fn wrapper_class_method_from_other_file() {
    let seed = vec![seed_fn(
      "fn:src/controllers/user.ts#UserController.getRoles",
      "UserController.getRoles",
      "src/controllers/user.ts",
    )];
    let source = r#"
export function routes(router) {
  router.get('/roles', (req, res, next) => { next(); }, wrapper(UserController.getRoles));
}
"#;
    let result = extract_with_seed(&[("src/routes/user.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:GET /roles",
      "fn:src/controllers/user.ts#UserController.getRoles"
    ));
  }

  #[test]
  fn wrapper_multiline_no_semicolon() {
    let seed = vec![seed_fn(
      "fn:src/controllers/user.ts#UserController.getRoles",
      "UserController.getRoles",
      "src/controllers/user.ts",
    )];
    let source = r#"
const router = express.Router()
router.get(
  '/roles',
  (req, res, next) => {
    CheckAuth.check(req, res, next, 'user_create')
  },
  wrapper(UserController.getRoles)
)
"#;
    let result = extract_with_seed(&[("src/routes/user/index.ts", source)], &seed);
    assert!(
      handles(
        &result,
        "route:GET /roles",
        "fn:src/controllers/user.ts#UserController.getRoles"
      ),
      "nodes={:?} edges={:?}",
      result.nodes.iter().map(|n| &n.id).collect::<Vec<_>>(),
      result
        .edges
        .iter()
        .map(|e| format!("{}-{}->{}", e.src, e.kind, e.dst))
        .collect::<Vec<_>>()
    );
  }

  #[test]
  fn member_expression_class_method() {
    let seed = vec![seed_fn(
      "fn:src/controllers/user.ts#UserController.getRoles",
      "UserController.getRoles",
      "src/controllers/user.ts",
    )];
    let source = r#"
export function routes(router) {
  router.get('/roles', UserController.getRoles);
}
"#;
    let result = extract_with_seed(&[("src/routes/user.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:GET /roles",
      "fn:src/controllers/user.ts#UserController.getRoles"
    ));
  }

  #[test]
  fn cjs_require_member_handler() {
    let seed = vec![seed_fn(
      "fn:controllers/home.js#index",
      "index",
      "controllers/home.js",
    )];
    let result = extract_with_seed(
      &[
        (
          "app.js",
          "const homeController = require('./controllers/home');\nfunction mount(app) { app.get('/', homeController.index); }\n",
        ),
        ("controllers/home.js", "exports.index = function () {}\n"),
      ],
      &seed,
    );
    assert!(handles(
      &result,
      "route:GET /",
      "fn:controllers/home.js#index"
    ));
  }

  #[test]
  fn skips_non_literal_path() {
    let seed = vec![seed_fn("fn:src/a.ts#getUsers", "getUsers", "src/a.ts")];
    let result = extract_with_seed(
      &[(
        "src/a.ts",
        "export function getUsers() {}\nexport function mount(app, path) { app.get(path, getUsers); }",
      )],
      &seed,
    );
    assert!(result.edges.is_empty());
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn skips_anonymous_handler() {
    let seed = vec![seed_fn("fn:src/a.ts#getUsers", "getUsers", "src/a.ts")];
    let result = extract_with_seed(
      &[(
        "src/a.ts",
        "export function mount(app) { app.get('/users', (req, res) => {}); }",
      )],
      &seed,
    );
    assert!(result.edges.is_empty());
  }

  #[test]
  fn skips_without_seed() {
    let result = extract_with_seed(
      &[(
        "src/a.ts",
        "export function getUsers() {}\nexport function mount(app) { app.get('/users', getUsers); }",
      )],
      &[],
    );
    assert!(result.edges.is_empty());
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn skips_app_use() {
    let seed = vec![seed_fn("fn:src/a.ts#auth", "auth", "src/a.ts")];
    let result = extract_with_seed(
      &[(
        "src/a.ts",
        "export function auth() {}\nexport function mount(app) { app.use('/users', auth); }",
      )],
      &seed,
    );
    assert!(result.edges.is_empty());
  }

  #[test]
  fn same_file_mount_prefixes_path() {
    let seed = vec![seed_fn("fn:src/app.ts#getRoles", "getRoles", "src/app.ts")];
    let source = r#"
import { Router } from 'express'
export function getRoles() {}
const r = Router()
r.get('/roles', getRoles)
export function mount(app) {
  app.use('/user', r)
}
"#;
    let result = extract_with_seed(&[("src/app.ts", source)], &seed);
    assert!(
      handles(&result, "route:GET /user/roles", "fn:src/app.ts#getRoles"),
      "nodes={:?} edges={:?}",
      result.nodes.iter().map(|n| &n.id).collect::<Vec<_>>(),
      result
        .edges
        .iter()
        .map(|e| format!("{}-{}->{}", e.src, e.kind, e.dst))
        .collect::<Vec<_>>()
    );
    assert!(!result.nodes.iter().any(|n| n.id == "route:GET /roles"));
  }

  #[test]
  fn unmounted_router_keeps_literal_path() {
    let seed = vec![seed_fn(
      "fn:src/routes/user/index.ts#getRoles",
      "getRoles",
      "src/routes/user/index.ts",
    )];
    let source = r#"
const router = express.Router()
export function getRoles() {}
router.get('/roles', getRoles)
export default router
"#;
    let result = extract_with_seed(&[("src/routes/user/index.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:GET /roles",
      "fn:src/routes/user/index.ts#getRoles"
    ));
  }

  #[test]
  fn nested_default_import_mount() {
    let seed = vec![seed_fn(
      "fn:src/controllers/user.ts#UserController.getRoles",
      "UserController.getRoles",
      "src/controllers/user.ts",
    )];
    let user = r#"
import express from 'express'
const router = express.Router()
router.get('/roles', wrapper(UserController.getRoles))
export default router
"#;
    let routes = r#"
import { Router } from 'express'
import user from './user'
const router = Router()
router.use('/user', user)
export default router
"#;
    let app = r#"
import routes from './routes'
export function main(app) {
  app.use('/v0', routes)
}
"#;
    let result = extract_with_seed(
      &[
        ("src/routes/user/index.ts", user),
        ("src/routes/index.ts", routes),
        ("src/index.ts", app),
      ],
      &seed,
    );
    assert!(
      handles(
        &result,
        "route:GET /v0/user/roles",
        "fn:src/controllers/user.ts#UserController.getRoles"
      ),
      "nodes={:?} edges={:?}",
      result.nodes.iter().map(|n| &n.id).collect::<Vec<_>>(),
      result
        .edges
        .iter()
        .map(|e| format!("{}-{}->{}", e.src, e.kind, e.dst))
        .collect::<Vec<_>>()
    );
    assert!(!result.nodes.iter().any(|n| n.id == "route:GET /roles"));
    assert!(!result.nodes.iter().any(|n| n.id == "route:GET /user/roles"));
  }
}
