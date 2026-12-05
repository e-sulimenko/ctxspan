use std::collections::HashMap;
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::parse::parse_source;

pub const CONFIDENCE: f32 = 0.90;

const HTTP_METHODS: &[(&str, &str)] = &[
  ("get", "GET"),
  ("post", "POST"),
  ("put", "PUT"),
  ("delete", "DELETE"),
  ("patch", "PATCH"),
];

#[derive(Debug, Default, Clone, Copy)]
pub struct AxumRoutesExtractor;

impl Extractor for AxumRoutesExtractor {
  fn name(&self) -> &str {
    "axum-routes"
  }

  fn files_of_interest(&self, files: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    files
      .iter()
      .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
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

    let rs_files: Vec<std::path::PathBuf> = ctx
      .files
      .iter()
      .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
      .cloned()
      .collect();
    let parts = ctx.map_files(&rs_files, |_, relative| {
      let absolute = repo_root.join(relative);
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let tree = parse_source(&source)?;
      let mut nodes = Vec::new();
      let mut edges = Vec::new();
      collect_routes(
        tree.root_node(),
        &source,
        &file_path,
        &resolver,
        &mut nodes,
        &mut edges,
      );
      Ok((nodes, edges))
    })?;

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for (part_nodes, part_edges) in parts {
      nodes.extend(part_nodes);
      edges.extend(part_edges);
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
  if let Some((_, name)) = id.rsplit_once('#') {
    return Some(name.to_owned());
  }
  id.rsplit("::").next().map(str::to_owned)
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
      push_route(
        nodes,
        edges,
        &method,
        &path,
        &fn_id,
        file_path,
        line_number(node.start_position().row),
      );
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
  if function.kind() != "field_expression" {
    return None;
  }
  let field = function.child_by_field_name("field")?;
  if node_text(field, source) != "route" {
    return None;
  }

  let args = node.child_by_field_name("arguments")?;
  if args.named_child_count() < 2 {
    return None;
  }
  let path = string_literal_text(args.named_child(0)?, source)?;
  let (method, handler) = method_and_handler(args.named_child(1)?, source)?;
  Some((method, path, handler))
}

fn method_and_handler(node: TsNode, source: &str) -> Option<(String, String)> {
  if node.kind() != "call_expression" {
    return None;
  }
  let function = node.child_by_field_name("function")?;
  let method = http_method(function, source)?;
  let args = node.child_by_field_name("arguments")?;
  let handler = handler_name(args.named_child(0)?, source)?;
  Some((method, handler))
}

fn http_method(node: TsNode, source: &str) -> Option<String> {
  let name = match node.kind() {
    "identifier" | "field_identifier" => node_text(node, source),
    "scoped_identifier" => node_text(node.child_by_field_name("name")?, source),
    _ => return None,
  };
  HTTP_METHODS
    .iter()
    .find(|(ident, _)| *ident == name)
    .map(|(_, method)| (*method).to_owned())
}

fn handler_name(node: TsNode, source: &str) -> Option<String> {
  match node.kind() {
    "identifier" => Some(node_text(node, source)),
    "scoped_identifier" => Some(node_text(node.child_by_field_name("name")?, source)),
    _ => None,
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
  match node.kind() {
    "string_literal" => Some(unquote(&node_text(node, source))),
    "raw_string_literal" => {
      let text = node_text(node, source);
      if let Some(rest) = text.strip_prefix('r') {
        let hashes = rest.chars().take_while(|c| *c == '#').count();
        let start = 1 + hashes;
        let end = text.len().saturating_sub(hashes);
        if end > start {
          return Some(text[start..end].to_owned());
        }
      }
      None
    }
    _ => None,
  }
}

fn unquote(s: &str) -> String {
  let s = s.trim();
  if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
    return s[1..s.len() - 1].to_owned();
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
      "ctxspan-axum-extract-{}-{}",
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
    let result = AxumRoutesExtractor.extract(&ctx).unwrap();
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

  #[test]
  fn route_post_handles_seed_fn() {
    let seed = vec![seed_fn(
      "fn:demo::create_user",
      "create_user",
      "src/main.rs",
    )];
    let result = extract_with_seed(
      &[(
        "src/main.rs",
        "fn create_user() {}\nfn app() { Router::new().route(\"/api/users\", post(create_user)); }",
      )],
      &seed,
    );
    assert!(result.nodes.iter().any(|n| n.id == "route:POST /api/users"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "HANDLES"
        && e.src == "route:POST /api/users"
        && e.dst == "fn:demo::create_user"
        && e.confidence >= 0.85
    }));
  }

  #[test]
  fn chained_routes_and_path_params() {
    let seed = vec![
      seed_fn("fn:demo::create_user", "create_user", "src/main.rs"),
      seed_fn("fn:demo::get_user", "get_user", "src/main.rs"),
    ];
    let source = r#"
fn create_user() {}
fn get_user() {}
fn app() {
  Router::new()
    .route("/api/users", post(create_user))
    .route("/api/users/{id}", get(get_user));
}
"#;
    let result = extract_with_seed(&[("src/main.rs", source)], &seed);
    assert!(result.edges.iter().any(|e| {
      e.kind == "HANDLES" && e.src == "route:POST /api/users" && e.dst == "fn:demo::create_user"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "HANDLES" && e.src == "route:GET /api/users/{id}" && e.dst == "fn:demo::get_user"
    }));
  }

  #[test]
  fn scoped_routing_post() {
    let seed = vec![seed_fn(
      "fn:demo::create_user",
      "create_user",
      "src/main.rs",
    )];
    let result = extract_with_seed(
      &[(
        "src/main.rs",
        "fn create_user() {}\nfn app() { r.route(\"/api/users\", axum::routing::post(create_user)); }",
      )],
      &seed,
    );
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "HANDLES" && e.src == "route:POST /api/users" }));
  }

  #[test]
  fn skips_non_literal_path() {
    let seed = vec![seed_fn(
      "fn:demo::create_user",
      "create_user",
      "src/main.rs",
    )];
    let result = extract_with_seed(
      &[(
        "src/main.rs",
        "fn create_user() {}\nfn app(path: &str) { r.route(path, post(create_user)); }",
      )],
      &seed,
    );
    assert!(result.edges.is_empty());
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn skips_without_seed() {
    let result = extract_with_seed(
      &[(
        "src/main.rs",
        "fn create_user() {}\nfn app() { r.route(\"/api/users\", post(create_user)); }",
      )],
      &[],
    );
    assert!(result.edges.is_empty());
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn unique_name_from_other_file() {
    let seed = vec![seed_fn(
      "fn:demo::handlers::create_user",
      "create_user",
      "src/handlers.rs",
    )];
    let result = extract_with_seed(
      &[(
        "src/main.rs",
        "fn app() { r.route(\"/api/users\", post(handlers::create_user)); }",
      )],
      &seed,
    );
    assert!(result
      .edges
      .iter()
      .any(|e| { e.dst == "fn:demo::handlers::create_user" && e.kind == "HANDLES" }));
  }
}
