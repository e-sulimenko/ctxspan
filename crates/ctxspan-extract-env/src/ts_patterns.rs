use std::collections::HashSet;

use ctxspan_core::{line_number, Edge, Node};
use tree_sitter::Node as TsNode;

use crate::ids::{env_id, file_id, mod_id_from_file_path};

pub const CONFIDENCE: f32 = 0.95;

pub fn collect_ts_env_reads(
  node: TsNode,
  source: &str,
  file_path: &str,
  known_fn_ids: &HashSet<String>,
  known_mod_file_ids: &HashSet<String>,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if let Some((env_name, line)) = process_env_access(node, source) {
    if let Some(caller_id) =
      enclosing_ts_reader_id(node, source, file_path, known_fn_ids, known_mod_file_ids)
    {
      push_env_read(nodes, edges, &caller_id, &env_name, file_path, line);
    }
  }

  for i in 0..node.named_child_count() {
    collect_ts_env_reads(
      node.named_child(i).unwrap(),
      source,
      file_path,
      known_fn_ids,
      known_mod_file_ids,
      nodes,
      edges,
    );
  }
}

fn process_env_access(node: TsNode, source: &str) -> Option<(String, u32)> {
  if node.kind() != "member_expression" {
    return None;
  }

  let object = node.child_by_field_name("object")?;
  let property = node.child_by_field_name("property")?;

  if !is_process_env(object, source) {
    return None;
  }

  match property.kind() {
    "property_identifier" | "identifier" => Some((
      node_text(property, source),
      line_number(property.start_position().row),
    )),
    "computed_property_name" => {
      let child = property.named_child(0)?;
      let text = string_literal_text(child, source)?;
      Some((text, line_number(child.start_position().row)))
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

fn enclosing_ts_reader_id(
  mut node: TsNode,
  source: &str,
  file_path: &str,
  known_fn_ids: &HashSet<String>,
  known_mod_file_ids: &HashSet<String>,
) -> Option<String> {
  let mut saw_callable = false;
  let mut saw_class = false;
  while let Some(parent) = node.parent() {
    node = parent;
    match node.kind() {
      "function_declaration" | "generator_function_declaration" => {
        saw_callable = true;
        let name = node
          .child_by_field_name("name")
          .map(|n| node_text(n, source))?;
        let id = format!("fn:{file_path}#{name}");
        if known_fn_ids.contains(&id) {
          return Some(id);
        }
      }
      "method_definition" => {
        saw_callable = true;
        let method_name = node
          .child_by_field_name("name")
          .map(|n| node_text(n, source))?;
        if method_name == "constructor" {
          continue;
        }
        if let Some(class_name) = enclosing_class_name(node, source) {
          let id = format!("fn:{file_path}#{class_name}.{method_name}");
          if known_fn_ids.contains(&id) {
            return Some(id);
          }
        }
      }
      "arrow_function" | "function_expression" | "function" | "generator_function" => {
        saw_callable = true;
        if let Some(name) = arrow_binding_name(node, source) {
          let id = format!("fn:{file_path}#{name}");
          if known_fn_ids.contains(&id) {
            return Some(id);
          }
        }
      }
      "class_declaration" | "class" => {
        saw_class = true;
      }
      _ => {}
    }
  }
  if saw_callable || saw_class {
    return None;
  }
  module_or_file_reader(file_path, known_mod_file_ids)
}

fn enclosing_class_name(mut node: TsNode, source: &str) -> Option<String> {
  while let Some(parent) = node.parent() {
    node = parent;
    if node.kind() == "class_declaration" || node.kind() == "class" {
      let name = node.child_by_field_name("name")?;
      return Some(node_text(name, source));
    }
  }
  None
}

fn arrow_binding_name(mut node: TsNode, source: &str) -> Option<String> {
  while let Some(parent) = node.parent() {
    match parent.kind() {
      "variable_declarator" => {
        let name = parent.child_by_field_name("name")?;
        if name.kind() != "identifier" {
          return None;
        }
        return Some(node_text(name, source));
      }
      "function_declaration" | "generator_function_declaration" | "method_definition" => {
        return None;
      }
      _ => {}
    }
    node = parent;
  }
  None
}

fn module_or_file_reader(file_path: &str, known_mod_file_ids: &HashSet<String>) -> Option<String> {
  let mod_id = mod_id_from_file_path(file_path);
  if known_mod_file_ids.contains(&mod_id) {
    return Some(mod_id);
  }
  let file_node_id = file_id(file_path);
  if known_mod_file_ids.contains(&file_node_id) {
    return Some(file_node_id);
  }
  None
}

fn push_env_read(
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
  caller_id: &str,
  env_name: &str,
  file_path: &str,
  line: u32,
) {
  let env_node_id = env_id(env_name);
  if !nodes.iter().any(|n| n.id == env_node_id) {
    nodes.push(Node {
      id: env_node_id.clone(),
      kind: "env".to_owned(),
      name: Some(env_name.to_owned()),
      path: Some(file_path.to_owned()),
      line: Some(line),
    });
  }
  if edges
    .iter()
    .any(|e| e.src == caller_id && e.dst == env_node_id && e.kind == "READS")
  {
    return;
  }
  edges.push(Edge::new(caller_id, env_node_id, "READS", CONFIDENCE).observed(file_path, line));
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
