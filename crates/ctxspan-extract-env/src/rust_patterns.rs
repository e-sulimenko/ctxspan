use std::collections::HashMap;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, Node};
use tree_sitter::{Node as TsNode, Parser};

use crate::ids::env_id;

pub const CONFIDENCE: f32 = 0.95;

pub fn collect_rust_env_reads(
  source: &str,
  file_path: &str,
  seed_fns: &[Node],
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) -> Result<()> {
  let mut parser = Parser::new();
  parser
    .set_language(&tree_sitter_rust::LANGUAGE.into())
    .context("set tree-sitter Rust language")?;
  let tree = parser.parse(source, None).context("parse Rust source")?;

  let fn_by_path_name: HashMap<(String, String), String> = seed_fns
    .iter()
    .filter(|n| n.kind == "fn")
    .filter_map(|n| {
      let name = n.name.clone()?;
      let path = n.path.clone()?;
      Some(((path, name), n.id.clone()))
    })
    .collect();

  collect_rust_env_reads_node(
    tree.root_node(),
    source,
    file_path,
    &fn_by_path_name,
    nodes,
    edges,
  );
  Ok(())
}

fn collect_rust_env_reads_node(
  node: TsNode,
  source: &str,
  file_path: &str,
  fn_by_path_name: &HashMap<(String, String), String>,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some((env_name, line)) = env_var_call(node, source) {
      if let Some(caller_id) = enclosing_rust_fn_id(node, source, file_path, fn_by_path_name) {
        push_env_read(nodes, edges, &caller_id, &env_name, file_path, line);
      }
    }
  }

  for i in 0..node.named_child_count() {
    collect_rust_env_reads_node(
      node.named_child(i).unwrap(),
      source,
      file_path,
      fn_by_path_name,
      nodes,
      edges,
    );
  }
}

fn env_var_call(node: TsNode, source: &str) -> Option<(String, u32)> {
  let function = node.child_by_field_name("function")?;
  if !is_env_var_callee(function, source) {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  for i in 0..args.named_child_count() {
    let arg = args.named_child(i).unwrap();
    if let Some(text) = string_literal_text(arg, source) {
      return Some((text, line_number(arg.start_position().row)));
    }
  }
  None
}

fn is_env_var_callee(node: TsNode, source: &str) -> bool {
  match node.kind() {
    "scoped_identifier" => {
      let text = node_text(node, source);
      text == "env::var" || text.ends_with("::env::var")
    }
    "field_expression" => {
      let field = node
        .child_by_field_name("field")
        .map(|n| node_text(n, source));
      field.as_deref() == Some("var")
        && node
          .child_by_field_name("value")
          .map(|v| is_env_path(v, source))
          .unwrap_or(false)
    }
    _ => false,
  }
}

fn is_env_path(node: TsNode, source: &str) -> bool {
  match node.kind() {
    "scoped_identifier" => {
      let text = node_text(node, source);
      text == "env" || text.ends_with("::env")
    }
    "identifier" => node_text(node, source) == "env",
    _ => false,
  }
}

fn enclosing_rust_fn_id(
  mut node: TsNode,
  source: &str,
  file_path: &str,
  fn_by_path_name: &HashMap<(String, String), String>,
) -> Option<String> {
  while let Some(parent) = node.parent() {
    node = parent;
    if node.kind() == "function_item" {
      let name = node
        .child_by_field_name("name")
        .map(|n| node_text(n, source))?;
      return fn_by_path_name.get(&(file_path.to_owned(), name)).cloned();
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
  if node.kind() == "string_literal" {
    return Some(unquote(&node_text(node, source)));
  }
  if node.kind() == "raw_string_literal" {
    let text = node_text(node, source);
    if text.starts_with("r#") {
      let inner = text.trim_start_matches('r');
      let hashes = inner.chars().take_while(|c| *c == '#').count();
      let start = 1 + hashes + 1;
      let end = text.len().saturating_sub(1 + hashes);
      if end > start {
        return Some(text[start..end].to_owned());
      }
    }
    return Some(text);
  }
  None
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
  use ctxspan_core::Node;

  #[test]
  fn env_var_call_reads() {
    let source = r#"fn verify() { let _ = std::env::var("JWT_SECRET"); }"#;
    let seed = vec![Node {
      id: "fn:demo::verify".to_owned(),
      kind: "fn".to_owned(),
      name: Some("verify".to_owned()),
      path: Some("src/lib.rs".to_owned()),

      line: None,
    }];
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    collect_rust_env_reads(source, "src/lib.rs", &seed, &mut nodes, &mut edges).unwrap();
    assert!(nodes.iter().any(|n| n.id == "env:JWT_SECRET"));
    assert!(edges
      .iter()
      .any(|e| { e.kind == "READS" && e.src == "fn:demo::verify" && e.dst == "env:JWT_SECRET" }));
  }
}
