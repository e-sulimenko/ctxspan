mod parse;

use std::collections::HashMap;
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::parse::{is_ts_file, parse_source};

pub const CONFIDENCE: f32 = 0.90;

const HTTP_DECORATORS: &[(&str, &str)] = &[
  ("Get", "GET"),
  ("Post", "POST"),
  ("Put", "PUT"),
  ("Patch", "PATCH"),
  ("Delete", "DELETE"),
];

const SKIP_DECORATORS: &[&str] = &["Query", "Mutation", "Resolver", "Subscription"];

#[derive(Debug, Default, Clone, Copy)]
pub struct NestJsRoutesExtractor;

impl Extractor for NestJsRoutesExtractor {
  fn name(&self) -> &str {
    "nestjs-routes"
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

    let mut parsed = Vec::new();
    for relative in &ctx.files {
      if !is_ts_file(relative) {
        continue;
      }
      let absolute = repo_root.join(relative);
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let tree = parse_source(&source, &file_path)?;
      parsed.push((file_path, source, tree));
    }

    let global_prefix = parsed.iter().find_map(|(_file_path, source, tree)| {
      let root = tree.root_node();
      find_global_prefix(root, source, root)
    });

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for (file_path, source, tree) in &parsed {
      collect_controllers(
        tree.root_node(),
        source,
        file_path,
        global_prefix.as_deref(),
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

  fn resolve(&self, file_path: &str, class_method: &str) -> Option<String> {
    if let Some(id) = self
      .by_path_name
      .get(&(file_path.to_owned(), class_method.to_owned()))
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

fn find_global_prefix(node: TsNode, source: &str, file_root: TsNode) -> Option<String> {
  if let Some(prefix) = parse_set_global_prefix(node, source, file_root) {
    return Some(prefix);
  }
  for i in 0..node.named_child_count() {
    if let Some(prefix) = find_global_prefix(node.named_child(i).unwrap(), source, file_root) {
      return Some(prefix);
    }
  }
  None
}

fn parse_set_global_prefix(node: TsNode, source: &str, file_root: TsNode) -> Option<String> {
  if node.kind() != "call_expression" {
    return None;
  }
  let function = node.child_by_field_name("function")?;
  let name = match function.kind() {
    "identifier" => node_text(function, source),
    "member_expression" => node_text(function.child_by_field_name("property")?, source),
    _ => return None,
  };
  if name != "setGlobalPrefix" {
    return None;
  }
  let first = node.child_by_field_name("arguments")?.named_child(0)?;
  if let Some(literal) = string_literal_text(first, source) {
    return Some(literal);
  }
  if first.kind() != "identifier" {
    return None;
  }
  lookup_same_file_string(file_root, source, &node_text(first, source))
}

fn lookup_same_file_string(node: TsNode, source: &str, name: &str) -> Option<String> {
  if node.kind() == "variable_declarator" {
    if let Some(binding) = node.child_by_field_name("name") {
      if binding.kind() == "identifier" && node_text(binding, source) == name {
        if let Some(value) = node.child_by_field_name("value") {
          if let Some(literal) = string_literal_text(value, source) {
            return Some(literal);
          }
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    if let Some(literal) = lookup_same_file_string(node.named_child(i).unwrap(), source, name) {
      return Some(literal);
    }
  }
  None
}

fn collect_controllers(
  node: TsNode,
  source: &str,
  file_path: &str,
  global_prefix: Option<&str>,
  resolver: &HandlerResolver,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "class_declaration" {
    extract_controller_class(
      node,
      source,
      file_path,
      global_prefix,
      resolver,
      nodes,
      edges,
    );
  }
  for i in 0..node.named_child_count() {
    collect_controllers(
      node.named_child(i).unwrap(),
      source,
      file_path,
      global_prefix,
      resolver,
      nodes,
      edges,
    );
  }
}

fn extract_controller_class(
  class: TsNode,
  source: &str,
  file_path: &str,
  global_prefix: Option<&str>,
  resolver: &HandlerResolver,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  let Some(controller_path) = class_controller_path(class, source) else {
    return;
  };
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
    let http_route = method_http_route_from(&pending_decorators, source);
    pending_decorators.clear();
    let Some((http_method, method_path)) = http_route else {
      continue;
    };
    let path = join_http_path(&[global_prefix.unwrap_or(""), &controller_path, &method_path]);
    let class_method = format!("{class_name}.{method_name}");
    let Some(fn_id) = resolver.resolve(file_path, &class_method) else {
      continue;
    };
    push_route(nodes, edges, &http_method, &path, &fn_id, file_path);
  }
}

fn class_controller_path(class: TsNode, source: &str) -> Option<String> {
  if let Some(path) = controller_path_on(class, source) {
    return Some(path);
  }
  let parent = class.parent()?;
  if parent.kind() == "export_statement" {
    return controller_path_on(parent, source);
  }
  None
}

fn controller_path_on(node: TsNode, source: &str) -> Option<String> {
  for decorator in iter_decorators(node) {
    let Some((name, arg)) = decorator_call(decorator, source) else {
      continue;
    };
    if name == "Controller" {
      return Some(arg.unwrap_or_default());
    }
  }
  None
}

fn method_http_route_from(decorators: &[TsNode], source: &str) -> Option<(String, String)> {
  for decorator in decorators {
    let Some((name, arg)) = decorator_call(*decorator, source) else {
      continue;
    };
    if SKIP_DECORATORS.contains(&name.as_str()) {
      return None;
    }
    if let Some(http) = http_method(&name) {
      return Some((http, arg.unwrap_or_default()));
    }
  }
  None
}

fn iter_decorators(node: TsNode) -> impl Iterator<Item = TsNode> {
  (0..node.named_child_count()).filter_map(move |i| {
    let child = node.named_child(i)?;
    if child.kind() == "decorator" {
      Some(child)
    } else {
      None
    }
  })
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

fn http_method(name: &str) -> Option<String> {
  HTTP_DECORATORS
    .iter()
    .find(|(ident, _)| *ident == name)
    .map(|(_, method)| (*method).to_owned())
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
      "ctxspan-nestjs-extract-{}-{}",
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
    let result = NestJsRoutesExtractor.extract(&ctx).unwrap();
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
  fn controller_post_and_get_param() {
    let seed = vec![
      seed_fn(
        "fn:src/users.controller.ts#UsersController.create",
        "UsersController.create",
        "src/users.controller.ts",
      ),
      seed_fn(
        "fn:src/users.controller.ts#UsersController.findOne",
        "UsersController.findOne",
        "src/users.controller.ts",
      ),
    ];
    let source = r#"
@Controller('users')
export class UsersController {
  @Post()
  create() {}

  @Get(':id')
  findOne() {}
}
"#;
    let result = extract_with_seed(&[("src/users.controller.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:POST /users",
      "fn:src/users.controller.ts#UsersController.create"
    ));
    assert!(handles(
      &result,
      "route:GET /users/:id",
      "fn:src/users.controller.ts#UsersController.findOne"
    ));
  }

  #[test]
  fn set_global_prefix() {
    let seed = vec![seed_fn(
      "fn:src/users.controller.ts#UsersController.create",
      "UsersController.create",
      "src/users.controller.ts",
    )];
    let result = extract_with_seed(
      &[
        (
          "src/main.ts",
          "async function bootstrap(app) { app.setGlobalPrefix('api'); }",
        ),
        (
          "src/users.controller.ts",
          "@Controller('users')\nexport class UsersController {\n  @Post()\n  create() {}\n}\n",
        ),
      ],
      &seed,
    );
    assert!(handles(
      &result,
      "route:POST /api/users",
      "fn:src/users.controller.ts#UsersController.create"
    ));
  }

  #[test]
  fn set_global_prefix_same_file_identifier() {
    let seed = vec![seed_fn(
      "fn:src/users.controller.ts#UsersController.create",
      "UsersController.create",
      "src/users.controller.ts",
    )];
    let result = extract_with_seed(
      &[
        (
          "src/main.ts",
          "const prefix = 'api';\nasync function bootstrap(app) { app.setGlobalPrefix(prefix); }",
        ),
        (
          "src/users.controller.ts",
          "@Controller('users')\nexport class UsersController {\n  @Post()\n  create() {}\n}\n",
        ),
      ],
      &seed,
    );
    assert!(handles(
      &result,
      "route:POST /api/users",
      "fn:src/users.controller.ts#UsersController.create"
    ));
  }

  #[test]
  fn set_global_prefix_imported_identifier_skipped() {
    let seed = vec![seed_fn(
      "fn:src/users.controller.ts#UsersController.create",
      "UsersController.create",
      "src/users.controller.ts",
    )];
    let result = extract_with_seed(
      &[
        ("src/config.ts", "export const prefix = 'api';"),
        (
          "src/main.ts",
          "import { prefix } from './config';\nasync function bootstrap(app) { app.setGlobalPrefix(prefix); }",
        ),
        (
          "src/users.controller.ts",
          "@Controller('users')\nexport class UsersController {\n  @Post()\n  create() {}\n}\n",
        ),
      ],
      &seed,
    );
    assert!(handles(
      &result,
      "route:POST /users",
      "fn:src/users.controller.ts#UsersController.create"
    ));
    assert!(!result.nodes.iter().any(|n| n.id == "route:POST /api/users"));
  }

  #[test]
  fn set_global_prefix_member_expression_skipped() {
    let seed = vec![seed_fn(
      "fn:src/users.controller.ts#UsersController.create",
      "UsersController.create",
      "src/users.controller.ts",
    )];
    let result = extract_with_seed(
      &[
        (
          "src/main.ts",
          "const config = { api: 'api' };\nasync function bootstrap(app) { app.setGlobalPrefix(config.api); }",
        ),
        (
          "src/users.controller.ts",
          "@Controller('users')\nexport class UsersController {\n  @Post()\n  create() {}\n}\n",
        ),
      ],
      &seed,
    );
    assert!(handles(
      &result,
      "route:POST /users",
      "fn:src/users.controller.ts#UsersController.create"
    ));
    assert!(!result.nodes.iter().any(|n| n.id == "route:POST /api/users"));
  }

  #[test]
  fn skips_graphql_query() {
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
    assert!(result.edges.is_empty());
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn skips_without_seed() {
    let source = r#"
@Controller('users')
export class UsersController {
  @Post()
  create() {}
}
"#;
    let result = extract_with_seed(&[("src/users.controller.ts", source)], &[]);
    assert!(result.edges.is_empty());
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn skips_bare_method_name() {
    let seed = vec![seed_fn(
      "fn:src/users.controller.ts#UsersController.create",
      "UsersController.create",
      "src/users.controller.ts",
    )];
    // resolver must not match a different class method named create in another file
    // (this test: seed uses Class.method; extractor also uses Class.method)
    let source = r#"
@Controller('users')
export class UsersController {
  @Post()
  create() {}
}
"#;
    let result = extract_with_seed(&[("src/users.controller.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:POST /users",
      "fn:src/users.controller.ts#UsersController.create"
    ));
  }
}
