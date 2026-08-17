use std::collections::{HashMap, HashSet};
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::ids::fn_id;
use crate::parse::{is_ts_file, parse_source};

pub const CONFIDENCE: f32 = 0.70;

const AXIOS_METHODS: &[(&str, &str)] = &[
  ("get", "GET"),
  ("post", "POST"),
  ("put", "PUT"),
  ("delete", "DELETE"),
  ("patch", "PATCH"),
];

#[derive(Debug, Default, Clone, Copy)]
pub struct HttpClientExtractor;

impl Extractor for HttpClientExtractor {
  fn name(&self) -> &str {
    "http-client"
  }

  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
    let repo_root = ctx
      .repo_root
      .canonicalize()
      .unwrap_or_else(|_| ctx.repo_root.clone());

    let seed_ids: HashSet<String> = ctx.seed_nodes.iter().map(|n| n.id.clone()).collect();
    let routes = RouteIndex::from_seed(&ctx.seed_nodes);
    let gql = GqlIndex::from_seed(&ctx.seed_nodes);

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
      collect_calls(
        tree.root_node(),
        &source,
        &file_path,
        &seed_ids,
        &routes,
        &gql,
        &mut edges,
      );
    }

    Ok(ExtractResult {
      nodes: Vec::new(),
      edges,
    })
  }
}

struct RouteIndex {
  by_method_path: HashMap<(String, String), String>,
}

impl RouteIndex {
  fn from_seed(nodes: &[Node]) -> Self {
    let mut by_method_path = HashMap::new();
    for node in nodes {
      if node.kind != "route" {
        continue;
      }
      if let Some((method, path)) = parse_route_id(&node.id) {
        by_method_path.insert((method, path), node.id.clone());
      }
    }
    Self { by_method_path }
  }

  fn get(&self, method: &str, path: &str) -> Option<&String> {
    self
      .by_method_path
      .get(&(method.to_owned(), path.to_owned()))
  }
}

struct GqlIndex {
  by_id: HashSet<String>,
  by_name: HashMap<String, Vec<String>>,
}

impl GqlIndex {
  fn from_seed(nodes: &[Node]) -> Self {
    let mut by_id = HashSet::new();
    let mut by_name: HashMap<String, Vec<String>> = HashMap::new();
    for node in nodes {
      if node.kind != "gql" {
        continue;
      }
      by_id.insert(node.id.clone());
      let mut names = Vec::new();
      if let Some(name) = node.name.clone() {
        names.push(name);
      }
      if let Some(rest) = node.id.strip_prefix("gql:") {
        names.push(rest.to_owned());
      }
      for name in names {
        let entry = by_name.entry(name).or_default();
        if !entry.contains(&node.id) {
          entry.push(node.id.clone());
        }
      }
    }
    Self { by_id, by_name }
  }

  fn resolve(&self, literal: &str) -> Option<String> {
    if self.by_id.contains(literal) {
      return Some(literal.to_owned());
    }
    if let Some(id) = literal.strip_prefix("gql:") {
      if self.by_id.contains(&format!("gql:{id}")) {
        return Some(format!("gql:{id}"));
      }
    }
    let matches = self.by_name.get(literal)?;
    if matches.len() == 1 {
      Some(matches[0].clone())
    } else {
      None
    }
  }
}

fn parse_route_id(id: &str) -> Option<(String, String)> {
  let rest = id.strip_prefix("route:")?;
  let (method, path) = rest.split_once(' ')?;
  Some((method.to_owned(), path.to_owned()))
}

fn collect_calls(
  node: TsNode,
  source: &str,
  file_path: &str,
  seed_ids: &HashSet<String>,
  routes: &RouteIndex,
  gql: &GqlIndex,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some(call) = parse_http_call(node, source) {
      if let Some(src) = enclosing_caller_id(node, source, file_path, seed_ids) {
        if let Some(dst) = resolve_target(&call, routes, gql) {
          push_edge(edges, Edge::new(src, dst, "CALLS", CONFIDENCE));
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_calls(
      node.named_child(i).unwrap(),
      source,
      file_path,
      seed_ids,
      routes,
      gql,
      edges,
    );
  }
}

struct HttpCall {
  method: String,
  literal: String,
}

fn parse_http_call(node: TsNode, source: &str) -> Option<HttpCall> {
  let function = node.child_by_field_name("function")?;
  let args = node.child_by_field_name("arguments")?;
  let first = args.named_child(0)?;
  let literal = string_literal_text(first, source)?;

  if function.kind() == "identifier" && node_text(function, source) == "fetch" {
    let method = args
      .named_child(1)
      .and_then(|second| object_method(second, source))
      .unwrap_or_else(|| "GET".to_owned());
    return Some(HttpCall { method, literal });
  }

  if function.kind() == "member_expression" {
    let object = function.child_by_field_name("object")?;
    let property = function.child_by_field_name("property")?;
    if object.kind() != "identifier" || node_text(object, source) != "axios" {
      return None;
    }
    let prop = node_text(property, source);
    let method = AXIOS_METHODS
      .iter()
      .find(|(name, _)| *name == prop)
      .map(|(_, method)| (*method).to_owned())?;
    return Some(HttpCall { method, literal });
  }

  None
}

fn resolve_target(call: &HttpCall, routes: &RouteIndex, gql: &GqlIndex) -> Option<String> {
  if let Some(path) = path_from_url(&call.literal) {
    return routes.get(&call.method, &path).cloned();
  }
  gql.resolve(&call.literal)
}

fn path_from_url(raw: &str) -> Option<String> {
  let without_query = raw.split('?').next().unwrap_or(raw);
  if without_query.starts_with('/') {
    return Some(without_query.to_owned());
  }
  let rest = without_query
    .strip_prefix("https://")
    .or_else(|| without_query.strip_prefix("http://"))?;
  let slash = rest.find('/')?;
  Some(rest[slash..].to_owned())
}

fn object_method(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "object" {
    return None;
  }
  for i in 0..node.named_child_count() {
    let pair = node.named_child(i).unwrap();
    if pair.kind() != "pair" {
      continue;
    }
    let key = pair.child_by_field_name("key")?;
    let key_text = node_text(key, source);
    let key_text = key_text.trim_matches(|c| c == '"' || c == '\'');
    if key_text != "method" {
      continue;
    }
    let value = pair.child_by_field_name("value")?;
    return string_literal_text(value, source).map(|s| s.to_ascii_uppercase());
  }
  None
}

fn enclosing_caller_id(
  mut node: TsNode,
  source: &str,
  file_path: &str,
  seed_ids: &HashSet<String>,
) -> Option<String> {
  while let Some(parent) = node.parent() {
    node = parent;
    match node.kind() {
      "function_declaration" | "generator_function_declaration" => {
        if let Some(name) = field_name(node, source, "name") {
          if let Some(id) = pick_caller(file_path, &name, seed_ids) {
            return Some(id);
          }
        }
      }
      "method_definition" => {
        let method_name = field_name(node, source, "name")?;
        if method_name == "constructor" {
          continue;
        }
        if let Some(class_node) = node
          .parent()
          .and_then(|p| p.parent())
          .filter(|p| p.kind() == "class_declaration")
        {
          if let Some(class_name) = field_name(class_node, source, "name") {
            let name = format!("{class_name}.{method_name}");
            if let Some(id) = pick_caller(file_path, &name, seed_ids) {
              return Some(id);
            }
          }
        }
        if let Some(id) = pick_caller(file_path, &method_name, seed_ids) {
          return Some(id);
        }
      }
      "variable_declarator" => {
        let Some(name_node) = node.child_by_field_name("name") else {
          continue;
        };
        if name_node.kind() != "identifier" {
          continue;
        }
        let Some(value) = node.child_by_field_name("value") else {
          continue;
        };
        if !is_function_like(value) {
          continue;
        }
        let name = node_text(name_node, source);
        if let Some(id) = pick_caller(file_path, &name, seed_ids) {
          return Some(id);
        }
      }
      _ => {}
    }
  }
  None
}

fn pick_caller(file_path: &str, name: &str, seed_ids: &HashSet<String>) -> Option<String> {
  let component = format!("component:{file_path}#{name}");
  if seed_ids.contains(&component) {
    return Some(component);
  }
  let function = fn_id(file_path, name);
  if seed_ids.contains(&function) {
    return Some(function);
  }
  None
}

fn is_function_like(node: TsNode) -> bool {
  matches!(
    node.kind(),
    "arrow_function"
      | "function"
      | "function_expression"
      | "generator_function"
      | "function_declaration"
      | "generator_function_declaration"
  )
}

fn field_name(node: TsNode, source: &str, field: &str) -> Option<String> {
  node
    .child_by_field_name(field)
    .map(|n| node_text(n, source))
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

fn push_edge(edges: &mut Vec<Edge>, edge: Edge) {
  if !edges
    .iter()
    .any(|e| e.src == edge.src && e.dst == edge.dst && e.kind == edge.kind)
  {
    edges.push(edge);
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;
  use std::sync::atomic::{AtomicU64, Ordering};

  fn extract_with_seed(files: &[(&str, &str)], seed: &[Node]) -> ExtractResult {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-http-client-{}-{}-{}",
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
    let result = HttpClientExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  fn seed_node(id: &str, kind: &str, name: &str, path: &str) -> Node {
    Node {
      id: id.to_owned(),
      kind: kind.to_owned(),
      name: Some(name.to_owned()),
      path: Some(path.to_owned()),
    }
  }

  fn calls(result: &ExtractResult, src: &str, dst: &str) -> bool {
    result
      .edges
      .iter()
      .any(|e| e.kind == "CALLS" && e.src == src && e.dst == dst && e.confidence >= 0.6)
  }

  fn route_get_users() -> Node {
    seed_node(
      "route:GET /api/users",
      "route",
      "GET /api/users",
      "src/app.ts",
    )
  }

  fn route_post_users() -> Node {
    seed_node(
      "route:POST /api/users",
      "route",
      "POST /api/users",
      "src/app.ts",
    )
  }

  fn fn_register() -> Node {
    seed_node(
      "fn:src/RegisterForm.ts#RegisterForm",
      "fn",
      "RegisterForm",
      "src/RegisterForm.ts",
    )
  }

  #[test]
  fn fetch_defaults_to_get() {
    let seed = vec![fn_register(), route_get_users()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { fetch('/api/users') }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "route:GET /api/users"
    ));
  }

  #[test]
  fn fetch_post_method_option() {
    let seed = vec![fn_register(), route_post_users()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { fetch('/api/users', { method: 'POST' }) }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "route:POST /api/users"
    ));
  }

  #[test]
  fn axios_post() {
    let seed = vec![fn_register(), route_post_users()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { axios.post('/api/users') }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "route:POST /api/users"
    ));
  }

  #[test]
  fn skips_template_string() {
    let seed = vec![fn_register(), route_get_users()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm(id) { fetch(`/api/users/${id}`) }\n",
      )],
      &seed,
    );
    assert!(result.edges.is_empty());
  }

  #[test]
  fn skips_without_seed_route() {
    let seed = vec![fn_register()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { fetch('/api/users') }\n",
      )],
      &seed,
    );
    assert!(result.edges.is_empty());
  }

  #[test]
  fn prefers_component_over_fn() {
    let seed = vec![
      fn_register(),
      seed_node(
        "component:src/RegisterForm.ts#RegisterForm",
        "component",
        "RegisterForm",
        "src/RegisterForm.ts",
      ),
      route_get_users(),
    ];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { fetch('/api/users') }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "component:src/RegisterForm.ts#RegisterForm",
      "route:GET /api/users"
    ));
    assert!(!calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "route:GET /api/users"
    ));
  }

  #[test]
  fn gql_literal_query_users() {
    let seed = vec![
      fn_register(),
      seed_node("gql:Query.users", "gql", "Query.users", "schema.graphql"),
    ];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { fetch('Query.users') }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "gql:Query.users"
    ));
  }
}
