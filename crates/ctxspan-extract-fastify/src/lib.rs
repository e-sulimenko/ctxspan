mod parse;

use std::collections::HashMap;
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::parse::{is_ts_file, parse_source};

pub const CONFIDENCE: f32 = 0.90;

const HTTP_METHODS: &[(&str, &str)] = &[
  ("get", "GET"),
  ("post", "POST"),
  ("put", "PUT"),
  ("delete", "DELETE"),
  ("patch", "PATCH"),
  ("head", "HEAD"),
  ("options", "OPTIONS"),
];

#[derive(Debug, Default, Clone, Copy)]
pub struct FastifyExtractor;

impl Extractor for FastifyExtractor {
  fn name(&self) -> &str {
    "fastify"
  }

  fn files_of_interest(&self, files: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    files
      .iter()
      .filter(|path| is_ts_file(path))
      .cloned()
      .collect()
  }

  fn per_file_independent(&self) -> bool {
    true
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
      if imports_express(&source) {
        continue;
      }
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let tree = parse_source(&source, &file_path)?;
      let prefixes = collect_prefixes(tree.root_node(), &source);
      collect_routes(
        tree.root_node(),
        &source,
        &file_path,
        &resolver,
        &prefixes,
        &mut nodes,
        &mut edges,
      );
    }

    Ok(ExtractResult { nodes, edges })
  }
}

struct HandlerResolver {
  by_path_name: HashMap<(String, String), String>,
}

impl HandlerResolver {
  fn from_seed(seed_fns: &[Node]) -> Self {
    let mut by_path_name = HashMap::new();
    for node in seed_fns {
      let Some(name) = fn_name(node) else {
        continue;
      };
      if let Some(path) = node.path.clone() {
        by_path_name.insert((path, name), node.id.clone());
      }
    }
    Self { by_path_name }
  }

  fn resolve(&self, file_path: &str, name: &str) -> Option<String> {
    self
      .by_path_name
      .get(&(file_path.to_owned(), name.to_owned()))
      .cloned()
  }
}

fn fn_name(node: &Node) -> Option<String> {
  if let Some(name) = node.name.clone() {
    return Some(name);
  }
  let id = node.id.strip_prefix("fn:")?;
  id.rsplit_once('#').map(|(_, name)| name.to_owned())
}

/// Express and Fastify share `router.get/post(...)`. A file that imports Express
/// must not emit Fastify routes, otherwise mounted Express routes reappear
/// unprefixed and attach to `route:POST /`.
fn imports_express(source: &str) -> bool {
  source.contains("from 'express'")
    || source.contains("from \"express\"")
    || source.contains("require('express')")
    || source.contains("require(\"express\")")
    || source.contains("from 'express/")
    || source.contains("require('express/")
}

#[derive(Debug, Default)]
struct Prefixes {
  by_start: HashMap<usize, String>,
  by_name: HashMap<String, String>,
}

fn collect_prefixes(node: TsNode, source: &str) -> Prefixes {
  let mut out = Prefixes::default();
  walk_register(node, source, &mut out);
  out
}

fn walk_register(node: TsNode, source: &str, out: &mut Prefixes) {
  if node.kind() == "call_expression" {
    apply_register(node, source, out);
  }
  for i in 0..node.named_child_count() {
    walk_register(node.named_child(i).unwrap(), source, out);
  }
}

fn apply_register(node: TsNode, source: &str, out: &mut Prefixes) {
  let Some(function) = node.child_by_field_name("function") else {
    return;
  };
  if function.kind() != "member_expression" {
    return;
  }
  let Some(property) = function.child_by_field_name("property") else {
    return;
  };
  if node_text(property, source) != "register" {
    return;
  }
  let Some(args) = node.child_by_field_name("arguments") else {
    return;
  };
  let Some(plugin) = args.named_child(0) else {
    return;
  };
  let Some(opts) = args.named_child(1) else {
    return;
  };
  let Some(prefix) = object_string_prop(unwrap_ts(opts), source, "prefix") else {
    return;
  };
  if !prefix.starts_with('/') {
    return;
  }
  let plugin = unwrap_ts(plugin);
  match plugin.kind() {
    "identifier" => {
      out.by_name.insert(node_text(plugin, source), prefix);
    }
    "function_expression"
    | "arrow_function"
    | "function_declaration"
    | "generator_function"
    | "generator_function_declaration" => {
      out.by_start.insert(plugin.start_byte(), prefix);
    }
    _ => {}
  }
}

fn collect_routes(
  node: TsNode,
  source: &str,
  file_path: &str,
  resolver: &HandlerResolver,
  prefixes: &Prefixes,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    apply_route_call(node, source, file_path, resolver, prefixes, nodes, edges);
  }
  for i in 0..node.named_child_count() {
    collect_routes(
      node.named_child(i).unwrap(),
      source,
      file_path,
      resolver,
      prefixes,
      nodes,
      edges,
    );
  }
}

fn apply_route_call(
  node: TsNode,
  source: &str,
  file_path: &str,
  resolver: &HandlerResolver,
  prefixes: &Prefixes,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  let Some(function) = node.child_by_field_name("function") else {
    return;
  };
  if function.kind() != "member_expression" {
    return;
  }
  let Some(property) = function.child_by_field_name("property") else {
    return;
  };
  let method_name = node_text(property, source);
  let Some(args) = node.child_by_field_name("arguments") else {
    return;
  };
  let prefix = enclosing_prefix(node, source, prefixes);

  if method_name == "route" {
    let Some(obj) = args.named_child(0).map(unwrap_ts) else {
      return;
    };
    if obj.kind() != "object" {
      return;
    }
    let Some(url_node) = object_prop(obj, source, "url")
      .or_else(|| object_prop(obj, source, "path"))
      .map(unwrap_ts)
    else {
      return;
    };
    let Some(url) = string_literal_text(url_node, source) else {
      return;
    };
    if !url.starts_with('/') {
      return;
    }
    let line = line_number(url_node.start_position().row);
    let Some(handler) =
      object_prop(obj, source, "handler").and_then(|n| handler_name(unwrap_ts(n), source))
    else {
      return;
    };
    let Some(fn_id) = resolver.resolve(file_path, &handler) else {
      return;
    };
    for method in object_methods(obj, source) {
      push_route(
        nodes,
        edges,
        &method,
        &join_path(&prefix, &url),
        &fn_id,
        file_path,
        line,
      );
    }
    return;
  }

  let Some(http) = http_method(&method_name) else {
    return;
  };
  let Some(first) = args.named_child(0) else {
    return;
  };
  let first = unwrap_ts(first);
  let Some(path) = string_literal_text(first, source).filter(|p| p.starts_with('/')) else {
    return;
  };
  let line = line_number(first.start_position().row);
  let Some(handler) = last_handler_after(args, 1, source) else {
    return;
  };
  let Some(fn_id) = resolver.resolve(file_path, &handler) else {
    return;
  };
  push_route(
    nodes,
    edges,
    &http,
    &join_path(&prefix, &path),
    &fn_id,
    file_path,
    line,
  );
}

fn enclosing_prefix(mut node: TsNode, source: &str, prefixes: &Prefixes) -> String {
  let mut found = String::new();
  while let Some(parent) = node.parent() {
    node = parent;
    match node.kind() {
      "function_declaration" | "generator_function_declaration" => {
        if let Some(p) = prefixes.by_start.get(&node.start_byte()) {
          found = join_path(p, &found);
        } else if let Some(name) = node
          .child_by_field_name("name")
          .map(|n| node_text(n, source))
        {
          if let Some(p) = prefixes.by_name.get(&name) {
            found = join_path(p, &found);
          }
        }
      }
      "function_expression" | "arrow_function" | "generator_function" => {
        if let Some(p) = prefixes.by_start.get(&node.start_byte()) {
          found = join_path(p, &found);
        }
      }
      _ => {}
    }
  }
  found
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
    "member_expression" => {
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
    _ => None,
  }
}

fn object_methods(obj: TsNode, source: &str) -> Vec<String> {
  let Some(value) = object_prop(obj, source, "method") else {
    return Vec::new();
  };
  let value = unwrap_ts(value);
  if let Some(one) = string_literal_text(value, source) {
    return normalize_method(&one).into_iter().collect();
  }
  if value.kind() == "array" {
    let mut out = Vec::new();
    for i in 0..value.named_child_count() {
      if let Some(m) = string_literal_text(unwrap_ts(value.named_child(i).unwrap()), source) {
        if let Some(norm) = normalize_method(&m) {
          out.push(norm);
        }
      }
    }
    return out;
  }
  Vec::new()
}

fn normalize_method(raw: &str) -> Option<String> {
  let upper = raw.trim().to_uppercase();
  HTTP_METHODS
    .iter()
    .find(|(_, m)| *m == upper)
    .map(|(_, m)| (*m).to_owned())
}

fn object_string_prop(obj: TsNode, source: &str, key: &str) -> Option<String> {
  object_prop(obj, source, key).and_then(|n| string_literal_text(unwrap_ts(n), source))
}

fn object_prop<'a>(obj: TsNode<'a>, source: &str, key: &str) -> Option<TsNode<'a>> {
  if obj.kind() != "object" {
    return None;
  }
  for i in 0..obj.named_child_count() {
    let pair = obj.named_child(i).unwrap();
    if pair.kind() != "pair" {
      continue;
    }
    let Some(k) = pair.child_by_field_name("key") else {
      continue;
    };
    let key_text = node_text(k, source)
      .trim_matches(|c| c == '"' || c == '\'')
      .to_owned();
    if key_text == key {
      return pair.child_by_field_name("value");
    }
  }
  None
}

fn unwrap_ts(mut node: TsNode) -> TsNode {
  loop {
    match node.kind() {
      "as_expression" | "type_assertion" | "parenthesized_expression" | "satisfies_expression" => {
        if let Some(inner) = node
          .child_by_field_name("value")
          .or_else(|| node.named_child(0))
        {
          node = inner;
          continue;
        }
      }
      _ => {}
    }
    break;
  }
  node
}

fn join_path(prefix: &str, path: &str) -> String {
  if prefix.is_empty() {
    return path.to_owned();
  }
  let mut segs = Vec::new();
  for part in [prefix, path] {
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
    "string" => {
      if node.named_child_count() > 0 {
        let mut parts = String::new();
        for i in 0..node.named_child_count() {
          let child = node.named_child(i).unwrap();
          if child.kind() == "string_fragment" || child.kind() == "escape_sequence" {
            parts.push_str(&node_text(child, source));
          }
        }
        if !parts.is_empty() {
          return Some(parts);
        }
      }
      Some(unquote(&node_text(node, source)))
    }
    "template_string" => {
      for i in 0..node.named_child_count() {
        if node.named_child(i).unwrap().kind() == "template_substitution" {
          return None;
        }
      }
      let text = unquote(&node_text(node, source));
      if text.is_empty() {
        None
      } else {
        Some(text)
      }
    }
    _ => None,
  }
}

fn unquote(s: &str) -> String {
  let s = s.trim();
  if s.len() >= 2 {
    let bytes = s.as_bytes();
    let quote = bytes[0];
    if (quote == b'"' || quote == b'\'' || quote == b'`') && bytes[s.len() - 1] == quote {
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

  fn extract_with_seed(files: &[(&str, &str)], seed: &[(&str, &str)]) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-fastify-extract-{}-{}",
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
    let seed_nodes = seed
      .iter()
      .map(|(id, path)| Node {
        id: (*id).to_owned(),
        kind: "fn".to_owned(),
        name: id.rsplit_once('#').map(|(_, n)| n.to_owned()),
        path: Some((*path).to_owned()),

        line: None,
      })
      .collect();
    let ctx = ExtractContext::with_seed(
      &tmp,
      files.iter().map(|(rel, _)| PathBuf::from(*rel)).collect(),
      seed_nodes,
      Vec::new(),
    );
    let result = FastifyExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn get_post_and_register_prefix() {
    let result = extract_with_seed(
      &[(
        "src/app.ts",
        "export async function health() {}\nexport async function listUsers() {}\nexport async function createUser() {}\nexport async function build(fastify) {\n  fastify.get('/health', health);\n  await fastify.register(async function users(app) {\n    app.get('/users', listUsers);\n    app.post('/users', createUser);\n  }, { prefix: '/api' });\n}\n",
      )],
      &[
        ("fn:src/app.ts#health", "src/app.ts"),
        ("fn:src/app.ts#listUsers", "src/app.ts"),
        ("fn:src/app.ts#createUser", "src/app.ts"),
        ("fn:src/app.ts#build", "src/app.ts"),
        ("fn:src/app.ts#users", "src/app.ts"),
      ],
    );
    assert!(result.nodes.iter().any(|n| n.id == "route:GET /health"));
    assert!(result.nodes.iter().any(|n| n.id == "route:GET /api/users"));
    assert!(result.nodes.iter().any(|n| n.id == "route:POST /api/users"));
    assert!(!result.nodes.iter().any(|n| n.id == "route:GET /users"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "HANDLES" && e.src == "route:GET /api/users" && e.dst == "fn:src/app.ts#listUsers"
    }));
  }

  #[test]
  fn route_object_and_named_plugin() {
    let result = extract_with_seed(
      &[(
        "src/app.ts",
        "export async function ping() {}\nasync function plugin(app) { app.get('/ping', ping); }\nexport async function build(fastify) {\n  fastify.route({ method: 'GET', url: '/ready', handler: ping });\n  await fastify.register(plugin, { prefix: '/v1' });\n}\n",
      )],
      &[
        ("fn:src/app.ts#ping", "src/app.ts"),
        ("fn:src/app.ts#plugin", "src/app.ts"),
        ("fn:src/app.ts#build", "src/app.ts"),
      ],
    );
    assert!(result.nodes.iter().any(|n| n.id == "route:GET /ready"));
    assert!(result.nodes.iter().any(|n| n.id == "route:GET /v1/ping"));
  }

  #[test]
  fn skips_express_router_files() {
    let result = extract_with_seed(
      &[
        (
          "src/api.js",
          "const express = require('express');\nconst app = express();\napp.post('/hook', handler);\n",
        ),
        (
          "src/app.ts",
          "import {Router} from 'express';\nexport const router = Router();\nrouter.post('/', handler);\n",
        ),
        (
          "src/fast.ts",
          "export async function build(fastify) { fastify.get('/fast', handler); }\n",
        ),
      ],
      &[
        ("fn:src/api.js#handler", "src/api.js"),
        ("fn:src/app.ts#handler", "src/app.ts"),
        ("fn:src/fast.ts#handler", "src/fast.ts"),
      ],
    );
    assert!(result.nodes.iter().any(|n| n.id == "route:GET /fast"));
    assert!(!result.nodes.iter().any(|n| n.id == "route:POST /hook"));
    assert!(!result.nodes.iter().any(|n| n.id == "route:POST /"));
  }

  #[test]
  fn skips_ident_path_and_anon() {
    let result = extract_with_seed(
      &[(
        "src/skip.ts",
        "export function bad(fastify, path) {\n  fastify.get(path, ok);\n  fastify.get('/x', (req, reply) => {});\n}\nexport function ok() {}\n",
      )],
      &[
        ("fn:src/skip.ts#bad", "src/skip.ts"),
        ("fn:src/skip.ts#ok", "src/skip.ts"),
      ],
    );
    assert!(result.nodes.is_empty());
  }
}
