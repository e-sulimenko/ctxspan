use std::collections::HashSet;

use ctxspan_core::{line_number, Edge};
use tree_sitter::{Node as TsNode, Tree};

use crate::ids::class_id;

pub const CONFIDENCE: f32 = 0.90;

pub fn extract_heritage(
  source: &str,
  tree: &Tree,
  file_path: &str,
  known_ids: &HashSet<String>,
) -> Vec<Edge> {
  let mut edges = Vec::new();
  walk_node(tree.root_node(), source, file_path, known_ids, &mut edges);
  edges
}

fn walk_node(
  node: TsNode,
  source: &str,
  file_path: &str,
  known_ids: &HashSet<String>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "class_declaration" {
    if let Some(name) = field_name(node, source, "name") {
      let src = class_id(file_path, &name);
      if known_ids.contains(&src) {
        push_heritage_edges(node, source, file_path, &src, known_ids, edges);
      }
    }
  }

  for i in 0..node.named_child_count() {
    walk_node(
      node.named_child(i).unwrap(),
      source,
      file_path,
      known_ids,
      edges,
    );
  }
}

fn push_heritage_edges(
  class: TsNode,
  source: &str,
  file_path: &str,
  src: &str,
  known_ids: &HashSet<String>,
  edges: &mut Vec<Edge>,
) {
  for i in 0..class.named_child_count() {
    let child = class.named_child(i).unwrap();
    match child.kind() {
      "class_heritage" => {
        collect_clause_edges(child, source, file_path, src, known_ids, edges);
      }
      "extends_clause" => {
        collect_type_edges(child, source, file_path, src, "EXTENDS", known_ids, edges);
      }
      "implements_clause" => {
        collect_type_edges(
          child,
          source,
          file_path,
          src,
          "IMPLEMENTS",
          known_ids,
          edges,
        );
      }
      _ => {}
    }
  }
}

fn collect_clause_edges(
  heritage: TsNode,
  source: &str,
  file_path: &str,
  src: &str,
  known_ids: &HashSet<String>,
  edges: &mut Vec<Edge>,
) {
  for i in 0..heritage.named_child_count() {
    let child = heritage.named_child(i).unwrap();
    match child.kind() {
      "extends_clause" => {
        collect_type_edges(child, source, file_path, src, "EXTENDS", known_ids, edges)
      }
      "implements_clause" => collect_type_edges(
        child,
        source,
        file_path,
        src,
        "IMPLEMENTS",
        known_ids,
        edges,
      ),
      // JS `class_heritage`: `extends User` without an `extends_clause` wrapper.
      "generic_type" | "type_identifier" | "identifier" => {
        collect_type_edges(child, source, file_path, src, "EXTENDS", known_ids, edges)
      }
      _ => {}
    }
  }
}

fn collect_type_edges(
  clause: TsNode,
  source: &str,
  file_path: &str,
  src: &str,
  kind: &str,
  known_ids: &HashSet<String>,
  edges: &mut Vec<Edge>,
) {
  for (name, line) in type_names(clause, source) {
    let Some(dst) = resolve_class(file_path, &name, known_ids) else {
      continue;
    };
    if dst == src {
      continue;
    }
    push_edge(edges, src, &dst, kind, file_path, line);
  }
}

fn type_names(node: TsNode, source: &str) -> Vec<(String, u32)> {
  let mut names = Vec::new();
  collect_type_names(node, source, &mut names);
  names
}

fn collect_type_names(node: TsNode, source: &str, names: &mut Vec<(String, u32)>) {
  match node.kind() {
    "extends_clause" | "implements_clause" => {
      for i in 0..node.named_child_count() {
        collect_type_names(node.named_child(i).unwrap(), source, names);
      }
    }
    "generic_type" => {
      if let Some(name) = generic_type_name(node, source) {
        names.push(name);
      }
    }
    "type_identifier" | "identifier" => {
      let name = node_text(node, source);
      if !name.is_empty() {
        names.push((name, line_number(node.start_position().row)));
      }
    }
    "nested_type_identifier" | "member_expression" => {}
    _ => {
      for i in 0..node.named_child_count() {
        collect_type_names(node.named_child(i).unwrap(), source, names);
      }
    }
  }
}

fn generic_type_name(node: TsNode, source: &str) -> Option<(String, u32)> {
  if let Some(name) = node.child_by_field_name("name") {
    return match name.kind() {
      "type_identifier" | "identifier" => {
        let text = node_text(name, source);
        if text.is_empty() {
          None
        } else {
          Some((text, line_number(name.start_position().row)))
        }
      }
      _ => None,
    };
  }
  for i in 0..node.named_child_count() {
    let child = node.named_child(i).unwrap();
    if child.kind() == "type_identifier" || child.kind() == "identifier" {
      let text = node_text(child, source);
      if !text.is_empty() {
        return Some((text, line_number(child.start_position().row)));
      }
    }
  }
  None
}

fn resolve_class(file_path: &str, name: &str, known_ids: &HashSet<String>) -> Option<String> {
  let same_file = class_id(file_path, name);
  if known_ids.contains(&same_file) {
    return Some(same_file);
  }
  let hits: Vec<&String> = known_ids
    .iter()
    .filter(|id| id.starts_with("class:") && id.rsplit('#').next() == Some(name))
    .collect();
  match hits.len() {
    1 => Some(hits[0].clone()),
    _ => None,
  }
}

fn push_edge(edges: &mut Vec<Edge>, src: &str, dst: &str, kind: &str, file_path: &str, line: u32) {
  if edges
    .iter()
    .any(|e| e.src == src && e.dst == dst && e.kind == kind)
  {
    return;
  }
  edges.push(Edge::new(src, dst, kind, CONFIDENCE).observed(file_path, line));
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
