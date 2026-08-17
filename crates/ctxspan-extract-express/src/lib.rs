mod parse;

use std::collections::HashMap;
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::parse::{is_ts_file, parse_source};

pub const CONFIDENCE: f32 = 0.90;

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

    let mut nodes = Vec::new();
    let mut edges = Vec::new();

    for relative in &ctx.files {
      if !is_ts_file(relative) {
        continue;
      }
      let absolute = repo_root.join(relative);
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let tree = parse_source(&source, &file_path)?;
      collect_routes(
        tree.root_node(),
        &source,
        &file_path,
        &resolver,
        &mut nodes,
        &mut edges,
      );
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

fn collect_routes(
  node: TsNode,
  source: &str,
  file_path: &str,
  resolver: &HandlerResolver,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if let Some((method, path, handler)) = parse_route_call(node, source) {
    if let Some(fn_id) = resolver.resolve(file_path, &handler) {
      push_route(nodes, edges, &method, &path, &fn_id, file_path);
    }
  }

  for i in 0..node.named_child_count() {
    collect_routes(
      node.named_child(i).unwrap(),
      source,
      file_path,
      resolver,
      nodes,
      edges,
    );
  }
}

fn parse_route_call(node: TsNode, source: &str) -> Option<(String, String, String)> {
  if node.kind() != "call_expression" {
    return None;
  }
  let function = node.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let property = function.child_by_field_name("property")?;
  let method = http_method(&node_text(property, source))?;
  let args_node = node.child_by_field_name("arguments")?;
  let first = args_node.named_child(0)?;

  let (path, handler) = if let Some(path) = route_path_literal(first, source) {
    let handler = last_handler_after(args_node, 1, source)?;
    (path, handler)
  } else {
    let object = function.child_by_field_name("object")?;
    let path = route_path_from_chain(object, source)?;
    let handler = last_handler_after(args_node, 0, source)?;
    (path, handler)
  };

  Some((method, path, handler))
}

fn route_path_from_chain(mut node: TsNode, source: &str) -> Option<String> {
  loop {
    match node.kind() {
      "call_expression" => {
        let function = node.child_by_field_name("function")?;
        if function.kind() == "member_expression" {
          let property = function.child_by_field_name("property")?;
          if node_text(property, source) == "route" {
            let first = node.child_by_field_name("arguments")?.named_child(0)?;
            return route_path_literal(first, source);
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
) {
  let qualifier = format!("{method} {path}");
  let route_id = format!("route:{qualifier}");
  if !nodes.iter().any(|n| n.id == route_id) {
    nodes.push(Node {
      id: route_id.clone(),
      kind: "route".to_owned(),
      name: Some(qualifier),
      path: Some(file_path.to_owned()),
    });
  }
  if edges
    .iter()
    .any(|e| e.src == route_id && e.dst == fn_id && e.kind == "HANDLES")
  {
    return;
  }
  edges.push(Edge::new(route_id, fn_id, "HANDLES", CONFIDENCE));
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
    assert!(result.nodes.iter().any(|n| n.id == "route:GET /users"));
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
}
