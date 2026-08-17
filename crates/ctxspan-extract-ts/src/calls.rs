use std::collections::{HashMap, HashSet};

use ctxspan_core::Edge;
use tree_sitter::{Node as TsNode, Tree};

use crate::ids::fn_id;

pub const CONFIDENCE_SAME_MOD: f32 = 0.90;
pub const CONFIDENCE_IMPORT: f32 = 0.85;

#[derive(Debug, Clone)]
pub struct CallIndex {
  known_fn_ids: HashSet<String>,
  imports_by_mod: HashMap<String, Vec<String>>,
}

impl CallIndex {
  pub fn build(nodes: &[ctxspan_core::Node], edges: &[Edge]) -> Self {
    let known_fn_ids = nodes
      .iter()
      .filter(|n| n.kind == "fn")
      .map(|n| n.id.clone())
      .collect();

    let mut imports_by_mod: HashMap<String, Vec<String>> = HashMap::new();
    for edge in edges.iter().filter(|e| e.kind == "IMPORTS") {
      imports_by_mod
        .entry(edge.src.clone())
        .or_default()
        .push(edge.dst.clone());
    }

    Self {
      known_fn_ids,
      imports_by_mod,
    }
  }
}

pub fn extract_calls(
  source: &str,
  tree: &Tree,
  file_path: &str,
  mod_node_id: &str,
  index: &CallIndex,
) -> Vec<Edge> {
  let mut edges = Vec::new();
  walk_node(
    tree.root_node(),
    source,
    file_path,
    mod_node_id,
    index,
    &mut edges,
  );
  edges
}

fn walk_node(
  node: TsNode,
  source: &str,
  file_path: &str,
  mod_node_id: &str,
  index: &CallIndex,
  edges: &mut Vec<Edge>,
) {
  if is_function_declaration(node.kind()) {
    if let (Some(name), Some(body)) = (
      function_name(node, source),
      node.child_by_field_name("body"),
    ) {
      let caller_id = fn_id(file_path, &name);
      if index.known_fn_ids.contains(&caller_id) {
        walk_function_body(
          body,
          source,
          file_path,
          mod_node_id,
          &caller_id,
          index,
          edges,
        );
      }
    }
    return;
  }

  if node.kind() == "class_declaration" {
    if let Some(body) = node.child_by_field_name("body") {
      walk_class_methods(body, source, file_path, mod_node_id, index, edges);
    }
    return;
  }

  for i in 0..node.named_child_count() {
    walk_node(
      node.named_child(i).unwrap(),
      source,
      file_path,
      mod_node_id,
      index,
      edges,
    );
  }
}

fn walk_class_methods(
  body: TsNode,
  source: &str,
  file_path: &str,
  mod_node_id: &str,
  index: &CallIndex,
  edges: &mut Vec<Edge>,
) {
  let class_name = body
    .parent()
    .and_then(|p| p.child_by_field_name("name"))
    .map(|n| node_text(n, source));

  for i in 0..body.named_child_count() {
    let member = body.named_child(i).unwrap();
    if member.kind() != "method_definition" {
      continue;
    }
    let method_name = field_name(member, source, "name");
    let class_name = class_name.as_deref();
    let Some(method_name) = method_name else {
      continue;
    };
    if method_name == "constructor" {
      continue;
    }
    let caller_id = if let Some(class_name) = class_name {
      fn_id(file_path, &format!("{class_name}.{method_name}"))
    } else {
      fn_id(file_path, &method_name)
    };
    if !index.known_fn_ids.contains(&caller_id) {
      continue;
    }
    if let Some(body) = member.child_by_field_name("body") {
      walk_function_body(
        body,
        source,
        file_path,
        mod_node_id,
        &caller_id,
        index,
        edges,
      );
    }
  }
}

fn walk_function_body(
  node: TsNode,
  source: &str,
  file_path: &str,
  mod_node_id: &str,
  caller_id: &str,
  index: &CallIndex,
  edges: &mut Vec<Edge>,
) {
  if is_function_declaration(node.kind()) {
    return;
  }

  if node.kind() == "call_expression" {
    if let Some(function) = node.child_by_field_name("function") {
      if let Some((dst, confidence)) =
        resolve_call_target(function, source, file_path, mod_node_id, index)
      {
        push_call(edges, caller_id, &dst, confidence);
      }
    }
  }

  for i in 0..node.named_child_count() {
    walk_function_body(
      node.named_child(i).unwrap(),
      source,
      file_path,
      mod_node_id,
      caller_id,
      index,
      edges,
    );
  }
}

fn resolve_call_target(
  node: TsNode,
  source: &str,
  file_path: &str,
  mod_node_id: &str,
  index: &CallIndex,
) -> Option<(String, f32)> {
  match node.kind() {
    "identifier" => resolve_simple_name(&node_text(node, source), file_path, mod_node_id, index),
    "member_expression" => None,
    _ => None,
  }
}

fn resolve_simple_name(
  name: &str,
  file_path: &str,
  mod_node_id: &str,
  index: &CallIndex,
) -> Option<(String, f32)> {
  let same_mod = fn_id(file_path, name);
  if index.known_fn_ids.contains(&same_mod) {
    return Some((same_mod, CONFIDENCE_SAME_MOD));
  }

  let imported = index
    .imports_by_mod
    .get(mod_node_id)
    .into_iter()
    .flatten()
    .filter(|id| id.starts_with("fn:") && fn_name_matches(id, name))
    .cloned()
    .collect::<Vec<_>>();

  match imported.len() {
    1 => Some((imported[0].clone(), CONFIDENCE_IMPORT)),
    _ => None,
  }
}

fn fn_name_matches(fn_id: &str, name: &str) -> bool {
  fn_id.rsplit('#').next() == Some(name)
}

fn is_function_declaration(kind: &str) -> bool {
  matches!(
    kind,
    "function_declaration" | "generator_function_declaration" | "function"
  )
}

fn function_name(node: TsNode, source: &str) -> Option<String> {
  if let Some(name) = field_name(node, source, "name") {
    return Some(name);
  }
  if node.kind() == "function" {
    if let Some(decl) = node.child_by_field_name("declarator") {
      return field_name(decl, source, "name");
    }
  }
  None
}

fn push_call(edges: &mut Vec<Edge>, src: &str, dst: &str, confidence: f32) {
  if edges
    .iter()
    .any(|e| e.src == src && e.dst == dst && e.kind == "CALLS")
  {
    return;
  }
  edges.push(Edge {
    src: src.to_owned(),
    dst: dst.to_owned(),
    kind: "CALLS".to_owned(),
    confidence,
  });
}

fn field_name(node: TsNode, source: &str, field: &str) -> Option<String> {
  node
    .child_by_field_name(field)
    .map(|n| node_text(n, source))
    .filter(|s| !s.is_empty())
}

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}
