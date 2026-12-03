use std::collections::{HashMap, HashSet};

use ctxspan_core::{line_number, Edge};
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
        push_call(
          edges,
          caller_id,
          &dst,
          confidence,
          file_path,
          line_number(node.start_position().row),
        );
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
    "member_expression" | "optional_chain" => resolve_method_call(node, source, index),
    _ => None,
  }
}

fn resolve_method_call(node: TsNode, source: &str, index: &CallIndex) -> Option<(String, f32)> {
  let method = member_property_name(node, source)?;
  if let Some(ty) = member_object_identifier(node, source) {
    if let Some(hit) = unique_class_type_method(index, &ty, &method) {
      return Some(hit);
    }
  }
  unique_class_method(index, &method)
}

fn member_property_name(node: TsNode, source: &str) -> Option<String> {
  if let Some(name) = property_name_from_field(node, source) {
    return Some(name);
  }
  for i in 0..node.named_child_count() {
    let child = node.named_child(i).unwrap();
    if child.kind() == "optional_chain" {
      if let Some(name) = property_name_from_field(child, source) {
        return Some(name);
      }
    }
  }
  None
}

fn property_name_from_field(node: TsNode, source: &str) -> Option<String> {
  let prop = node.child_by_field_name("property")?;
  match prop.kind() {
    "property_identifier" | "private_property_identifier" | "identifier" => {
      let name = node_text(prop, source);
      if name.is_empty() {
        None
      } else {
        Some(name)
      }
    }
    _ => None,
  }
}

fn member_object_identifier(node: TsNode, source: &str) -> Option<String> {
  let object = node.child_by_field_name("object")?;
  if object.kind() != "identifier" {
    return None;
  }
  let name = node_text(object, source);
  if name.is_empty() {
    None
  } else {
    Some(name)
  }
}

fn unique_class_type_method(index: &CallIndex, ty: &str, method: &str) -> Option<(String, f32)> {
  let qual = format!("{ty}.{method}");
  let hits: Vec<&String> = index
    .known_fn_ids
    .iter()
    .filter(|id| id.rsplit('#').next() == Some(qual.as_str()))
    .collect();
  match hits.len() {
    1 => Some((hits[0].clone(), CONFIDENCE_IMPORT)),
    _ => None,
  }
}

/// Bare `obj.error()` without a type hint must not bind the only `.error` in the graph
/// (`this.logger.error` → `CommandLogger.error`). Typed `CommandLogger.error()` still resolves.
const AMBIGUOUS_METHOD_NAMES: &[&str] = &[
  "error", "warn", "log", "debug", "info", "trace", "verbose", "silly", "fatal", "assert",
];

fn unique_class_method(index: &CallIndex, method: &str) -> Option<(String, f32)> {
  if AMBIGUOUS_METHOD_NAMES.contains(&method) {
    return None;
  }
  let hits: Vec<&String> = index
    .known_fn_ids
    .iter()
    .filter(|id| class_method_name(id) == Some(method))
    .collect();
  match hits.len() {
    1 => Some((hits[0].clone(), CONFIDENCE_IMPORT)),
    _ => None,
  }
}

fn class_method_name(fn_id: &str) -> Option<&str> {
  let after_hash = fn_id.rsplit('#').next()?;
  after_hash.rsplit_once('.').map(|(_, method)| method)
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

fn push_call(
  edges: &mut Vec<Edge>,
  src: &str,
  dst: &str,
  confidence: f32,
  file_path: &str,
  line: u32,
) {
  if edges
    .iter()
    .any(|e| e.src == src && e.dst == dst && e.kind == "CALLS")
  {
    return;
  }
  edges.push(Edge::new(src, dst, "CALLS", confidence).observed(file_path, line));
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
