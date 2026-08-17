use std::collections::HashSet;

use ctxspan_core::{Edge, Node};
use tree_sitter::Node as TsNode;

use crate::ids::env_id;

pub const CONFIDENCE: f32 = 0.95;

pub fn collect_ts_env_reads(
  node: TsNode,
  source: &str,
  file_path: &str,
  known_fn_ids: &HashSet<String>,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if let Some(env_name) = process_env_access(node, source) {
    if let Some(caller_id) = enclosing_ts_fn_id(node, source, file_path, known_fn_ids) {
      push_env_read(nodes, edges, &caller_id, &env_name, file_path);
    }
  }

  for i in 0..node.named_child_count() {
    collect_ts_env_reads(
      node.named_child(i).unwrap(),
      source,
      file_path,
      known_fn_ids,
      nodes,
      edges,
    );
  }
}

fn process_env_access(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "member_expression" {
    return None;
  }

  let object = node.child_by_field_name("object")?;
  let property = node.child_by_field_name("property")?;

  if !is_process_env(object, source) {
    return None;
  }

  match property.kind() {
    "property_identifier" | "identifier" => Some(node_text(property, source)),
    "computed_property_name" => {
      let child = property.named_child(0)?;
      string_literal_text(child, source)
    }
    _ => None,
  }
}

fn is_process_env(node: TsNode, source: &str) -> bool {
  if node.kind() != "member_expression" {
    return false;
  }
  let object = match node.child_by_field_name("object") {
    Some(o) => o,
    None => return false,
  };
  let property = match node.child_by_field_name("property") {
    Some(p) => p,
    None => return false,
  };
  node_text(object, source) == "process" && node_text(property, source) == "env"
}

fn enclosing_ts_fn_id(
  mut node: TsNode,
  source: &str,
  file_path: &str,
  known_fn_ids: &HashSet<String>,
) -> Option<String> {
  while let Some(parent) = node.parent() {
    node = parent;
    match node.kind() {
      "function_declaration" | "generator_function_declaration" => {
        let name = node
          .child_by_field_name("name")
          .map(|n| node_text(n, source))?;
        let id = format!("fn:{file_path}#{name}");
        if known_fn_ids.contains(&id) {
          return Some(id);
        }
      }
      "method_definition" => {
        let method_name = node
          .child_by_field_name("name")
          .map(|n| node_text(n, source))?;
        if method_name == "constructor" {
          continue;
        }
        let id = format!("fn:{file_path}#{method_name}");
        if known_fn_ids.contains(&id) {
          return Some(id);
        }
      }
      _ => {}
    }
  }
  None
}

fn push_env_read(
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
  caller_id: &str,
  env_name: &str,
  file_path: &str,
) {
  let env_node_id = env_id(env_name);
  if !nodes.iter().any(|n| n.id == env_node_id) {
    nodes.push(Node {
      id: env_node_id.clone(),
      kind: "env".to_owned(),
      name: Some(env_name.to_owned()),
      path: Some(file_path.to_owned()),
    });
  }
  if edges
    .iter()
    .any(|e| e.src == caller_id && e.dst == env_node_id && e.kind == "READS")
  {
    return;
  }
  edges.push(Edge {
    src: caller_id.to_owned(),
    dst: env_node_id,
    kind: "READS".to_owned(),
    confidence: CONFIDENCE,
  });
}

fn string_literal_text(node: TsNode, source: &str) -> Option<String> {
  match node.kind() {
    "string" => {
      if node.named_child_count() > 0 {
        let mut parts = String::new();
        for i in 0..node.named_child_count() {
          let child = node.named_child(i).unwrap();
          if child.kind() == "string_fragment" {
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
      let mut parts = String::new();
      for i in 0..node.named_child_count() {
        let child = node.named_child(i).unwrap();
        if child.kind() == "string_fragment" {
          parts.push_str(&node_text(child, source));
        }
      }
      if parts.is_empty() {
        None
      } else {
        Some(parts)
      }
    }
    _ => None,
  }
}

fn unquote(s: &str) -> String {
  let s = s.trim();
  if s.len() >= 2 {
    if (s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')) {
      return s[1..s.len() - 1].to_owned();
    }
  }
  s.to_owned()
}

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}
