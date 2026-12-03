use ctxspan_core::{line_number, Edge, Node};
use tree_sitter::Node as TsNode;

use crate::{push_resolves, HandlerResolver};

const OP_TYPES: &[&str] = &["Query", "Mutation", "Subscription"];

pub fn extract_apollo_resolvers(
  node: TsNode,
  source: &str,
  file_path: &str,
  resolver: &HandlerResolver,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if let Some(object) = resolvers_object(node, source) {
    collect_op_maps(object, source, file_path, resolver, nodes, edges);
  }
  for i in 0..node.named_child_count() {
    extract_apollo_resolvers(
      node.named_child(i).unwrap(),
      source,
      file_path,
      resolver,
      nodes,
      edges,
    );
  }
}

fn resolvers_object<'a>(node: TsNode<'a>, source: &str) -> Option<TsNode<'a>> {
  match node.kind() {
    "pair" => {
      let key = pair_key_text(node, source)?;
      if key != "resolvers" {
        return None;
      }
      let value = node.child_by_field_name("value")?;
      (value.kind() == "object").then_some(value)
    }
    "variable_declarator" => {
      let name = node.child_by_field_name("name")?;
      if name.kind() != "identifier" || node_text(name, source) != "resolvers" {
        return None;
      }
      let value = node.child_by_field_name("value")?;
      (value.kind() == "object").then_some(value)
    }
    _ => None,
  }
}

fn collect_op_maps(
  object: TsNode,
  source: &str,
  file_path: &str,
  resolver: &HandlerResolver,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  for i in 0..object.named_child_count() {
    let child = object.named_child(i).unwrap();
    if child.kind() != "pair" {
      continue;
    }
    let Some(op_type) = pair_key_text(child, source) else {
      continue;
    };
    if !OP_TYPES.contains(&op_type.as_str()) {
      continue;
    }
    let Some(fields) = child.child_by_field_name("value") else {
      continue;
    };
    if fields.kind() != "object" {
      continue;
    }
    collect_fields(fields, source, file_path, &op_type, resolver, nodes, edges);
  }
}

fn collect_fields(
  object: TsNode,
  source: &str,
  file_path: &str,
  op_type: &str,
  resolver: &HandlerResolver,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  for i in 0..object.named_child_count() {
    let child = object.named_child(i).unwrap();
    match child.kind() {
      "pair" => {
        let Some(op_name) = pair_key_text(child, source) else {
          continue;
        };
        let Some(value) = child.child_by_field_name("value") else {
          continue;
        };
        if value.kind() != "identifier" {
          continue;
        }
        let fn_name = node_text(value, source);
        let Some(fn_id) = resolver.resolve(file_path, &fn_name) else {
          continue;
        };
        let site = child.child_by_field_name("key").unwrap_or(child);
        push_resolves(
          nodes,
          edges,
          op_type,
          &op_name,
          &fn_id,
          file_path,
          line_number(site.start_position().row),
        );
      }
      "shorthand_property_identifier" => {
        let fn_name = node_text(child, source);
        if fn_name.is_empty() {
          continue;
        }
        let Some(fn_id) = resolver.resolve(file_path, &fn_name) else {
          continue;
        };
        push_resolves(
          nodes,
          edges,
          op_type,
          &fn_name,
          &fn_id,
          file_path,
          line_number(child.start_position().row),
        );
      }
      _ => {}
    }
  }
}

fn pair_key_text(pair: TsNode, source: &str) -> Option<String> {
  let key = pair.child_by_field_name("key")?;
  match key.kind() {
    "identifier" | "property_identifier" => {
      let text = node_text(key, source);
      (!text.is_empty()).then_some(text)
    }
    "string" => {
      let text = node_text(key, source);
      let trimmed = text.trim();
      if trimmed.len() >= 2 {
        let bytes = trimmed.as_bytes();
        if (bytes[0] == b'"' && bytes[trimmed.len() - 1] == b'"')
          || (bytes[0] == b'\'' && bytes[trimmed.len() - 1] == b'\'')
        {
          return Some(trimmed[1..trimmed.len() - 1].to_owned());
        }
      }
      (!trimmed.is_empty()).then_some(trimmed.to_owned())
    }
    _ => None,
  }
}

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}
