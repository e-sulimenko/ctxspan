use std::collections::{HashMap, HashSet};

use ctxspan_core::{line_number, Edge};
use tree_sitter::{Node as TsNode, Tree};

use crate::module::symbol_id;
use crate::resolve::{filter_existing_targets, import_targets, resolve_in_crate, RustPath};

pub const CONFIDENCE_EXPLICIT: f32 = 0.95;
pub const CONFIDENCE_SAME_MOD: f32 = 0.90;
pub const CONFIDENCE_IMPORT: f32 = 0.85;

#[derive(Debug, Clone)]
pub struct CallIndex {
  known_fn_ids: HashSet<String>,
  impl_fn_ids: HashSet<String>,
  imports_by_mod: HashMap<String, Vec<String>>,
}

impl CallIndex {
  pub fn build(nodes: &[ctxspan_core::Node], edges: &[Edge], impl_fn_ids: HashSet<String>) -> Self {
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
      impl_fn_ids,
      imports_by_mod,
    }
  }
}

#[derive(Debug, Clone)]
enum Callee {
  Simple(String),
  Method(String),
  Path {
    prefix: Option<String>,
    segments: Vec<String>,
  },
}

pub fn extract_calls(
  source: &str,
  tree: &Tree,
  crate_name: &str,
  mod_segments: &[String],
  mod_node_id: &str,
  file_path: &str,
  index: &CallIndex,
) -> Vec<Edge> {
  let mut edges = Vec::new();
  walk_mod(
    tree.root_node(),
    source,
    file_path,
    crate_name,
    mod_segments,
    mod_node_id,
    mod_segments,
    None,
    index,
    &mut edges,
  );
  edges
}

fn walk_mod(
  node: TsNode,
  source: &str,
  file_path: &str,
  crate_name: &str,
  file_mod_segments: &[String],
  mod_node_id: &str,
  current_mod_segments: &[String],
  impl_ty: Option<&str>,
  index: &CallIndex,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "mod_item" && node.child_by_field_name("body").is_some() {
    if let Some(name) = field_name(node, source, "name") {
      let mut child_mod = current_mod_segments.to_vec();
      child_mod.push(name);
      let child_mod_id = crate::module::mod_id(crate_name, &child_mod);
      let body = node.child_by_field_name("body").unwrap();
      for i in 0..body.named_child_count() {
        walk_mod(
          body.named_child(i).unwrap(),
          source,
          file_path,
          crate_name,
          file_mod_segments,
          &child_mod_id,
          &child_mod,
          impl_ty,
          index,
          edges,
        );
      }
    }
    return;
  }

  if node.kind() == "impl_item" {
    let ty = crate::symbols::impl_type_name(node, source);
    for i in 0..node.named_child_count() {
      walk_mod(
        node.named_child(i).unwrap(),
        source,
        file_path,
        crate_name,
        file_mod_segments,
        mod_node_id,
        current_mod_segments,
        ty.as_deref(),
        index,
        edges,
      );
    }
    return;
  }

  if node.kind() == "function_item" {
    if let (Some(name), Some(body)) = (
      field_name(node, source, "name"),
      node.child_by_field_name("body"),
    ) {
      let qual = match impl_ty {
        Some(ty) => format!("{ty}.{name}"),
        None => name,
      };
      let caller_id = symbol_id("fn", crate_name, current_mod_segments, &qual);
      if index.known_fn_ids.contains(&caller_id) {
        walk_function_body(
          body,
          source,
          file_path,
          crate_name,
          current_mod_segments,
          mod_node_id,
          &caller_id,
          index,
          edges,
        );
      }
    }
    return;
  }

  for i in 0..node.named_child_count() {
    walk_mod(
      node.named_child(i).unwrap(),
      source,
      file_path,
      crate_name,
      file_mod_segments,
      mod_node_id,
      current_mod_segments,
      impl_ty,
      index,
      edges,
    );
  }
}

fn walk_function_body(
  node: TsNode,
  source: &str,
  file_path: &str,
  crate_name: &str,
  mod_segments: &[String],
  mod_node_id: &str,
  caller_id: &str,
  index: &CallIndex,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "function_item" {
    return;
  }

  if node.kind() == "call_expression" {
    if let Some(function) = node.child_by_field_name("function") {
      if let Some((dst, confidence)) = resolve_call_target(
        function,
        source,
        crate_name,
        mod_segments,
        mod_node_id,
        index,
      ) {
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
      crate_name,
      mod_segments,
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
  crate_name: &str,
  mod_segments: &[String],
  mod_node_id: &str,
  index: &CallIndex,
) -> Option<(String, f32)> {
  let callee = parse_callee(node, source)?;

  match callee {
    Callee::Simple(name) => {
      resolve_simple_name(&name, crate_name, mod_segments, mod_node_id, index)
    }
    Callee::Method(name) => unique_impl_method(index, &name),
    Callee::Path { prefix, segments } => {
      let is_explicit = matches!(
        prefix.as_deref(),
        Some("crate") | Some("super") | Some("self")
      );
      resolve_path_call(
        prefix.as_deref(),
        &segments,
        crate_name,
        mod_segments,
        index,
        if is_explicit {
          CONFIDENCE_EXPLICIT
        } else {
          CONFIDENCE_IMPORT
        },
      )
    }
  }
}

fn resolve_simple_name(
  name: &str,
  crate_name: &str,
  mod_segments: &[String],
  mod_node_id: &str,
  index: &CallIndex,
) -> Option<(String, f32)> {
  let same_mod = symbol_id("fn", crate_name, mod_segments, name);
  if index.known_fn_ids.contains(&same_mod) && !index.impl_fn_ids.contains(&same_mod) {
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

fn resolve_path_call(
  prefix: Option<&str>,
  segments: &[String],
  crate_name: &str,
  mod_segments: &[String],
  index: &CallIndex,
  confidence: f32,
) -> Option<(String, f32)> {
  if segments.is_empty() {
    return None;
  }
  let path = RustPath::from_segments(segments.to_vec());
  let resolved = resolve_in_crate(mod_segments, &path, prefix)?;
  let candidates = import_targets(crate_name, &resolved);
  let fn_targets: Vec<String> = filter_existing_targets(candidates, &index.known_fn_ids)
    .into_iter()
    .filter(|id| id.starts_with("fn:"))
    .collect();

  match fn_targets.len() {
    1 => Some((fn_targets[0].clone(), confidence)),
    n if n > 1 => None,
    _ => unique_impl_type_method(index, &resolved),
  }
}

fn unique_impl_method(index: &CallIndex, method: &str) -> Option<(String, f32)> {
  let hits: Vec<&String> = index
    .impl_fn_ids
    .iter()
    .filter(|id| impl_fn_method_name(id) == Some(method))
    .collect();
  match hits.len() {
    1 => Some((hits[0].clone(), CONFIDENCE_IMPORT)),
    _ => None,
  }
}

fn unique_impl_type_method(index: &CallIndex, resolved: &[String]) -> Option<(String, f32)> {
  if resolved.len() < 2 {
    return None;
  }
  let method = resolved.last()?;
  let ty = resolved.get(resolved.len() - 2)?;
  let qual = format!("{ty}.{method}");
  let hits: Vec<&String> = index
    .impl_fn_ids
    .iter()
    .filter(|id| id.rsplit("::").next() == Some(qual.as_str()))
    .collect();
  match hits.len() {
    1 => Some((hits[0].clone(), CONFIDENCE_IMPORT)),
    _ => None,
  }
}

fn impl_fn_method_name(fn_id: &str) -> Option<&str> {
  let last = fn_id.rsplit("::").next()?;
  last.rsplit_once('.').map(|(_, method)| method)
}

fn fn_name_matches(fn_id: &str, name: &str) -> bool {
  fn_id.rsplit("::").next() == Some(name)
}

fn parse_callee(node: TsNode, source: &str) -> Option<Callee> {
  match node.kind() {
    "identifier" => Some(Callee::Simple(node_text(node, source))),
    "macro_invocation" => None,
    "field_expression" => {
      let field = node.child_by_field_name("field")?;
      let name = node_text(field, source);
      if name.is_empty() {
        None
      } else {
        Some(Callee::Method(name))
      }
    }
    "scoped_identifier" => {
      let path = node.child_by_field_name("path")?;
      let name = node.child_by_field_name("name")?;
      let (prefix, mut segments) = parse_path(path, source)?;
      segments.push(node_text(name, source));
      Some(Callee::Path { prefix, segments })
    }
    _ => parse_path(node, source).map(|(prefix, segments)| Callee::Path { prefix, segments }),
  }
}

fn parse_path(node: TsNode, source: &str) -> Option<(Option<String>, Vec<String>)> {
  match node.kind() {
    "identifier" | "crate" | "super" | "self" => Some((Some(node_text(node, source)), Vec::new())),
    "scoped_identifier" => {
      let path = node.child_by_field_name("path")?;
      let name = node.child_by_field_name("name")?;
      let (prefix, mut segments) = parse_path(path, source)?;
      segments.push(node_text(name, source));
      Some((prefix, segments))
    }
    _ => None,
  }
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

#[cfg(test)]
mod tests {
  use super::*;
  use crate::parse;
  use ctxspan_core::Node;

  fn index_from(nodes: &[Node], edges: &[Edge]) -> CallIndex {
    CallIndex::build(nodes, edges, HashSet::new())
  }

  #[test]
  fn resolves_same_module_call() {
    let nodes = vec![
      Node {
        id: "fn:demo::a".into(),
        kind: "fn".into(),
        name: Some("a".into()),
        path: None,

        line: None,
      },
      Node {
        id: "fn:demo::b".into(),
        kind: "fn".into(),
        name: Some("b".into()),
        path: None,

        line: None,
      },
    ];
    let index = index_from(&nodes, &[]);
    let source = "fn a() { b(); }";
    let tree = parse::parse_source(source).unwrap();
    let edges = extract_calls(source, &tree, "demo", &[], "mod:demo", "src/lib.rs", &index);
    assert!(edges.iter().any(|e| {
      e.kind == "CALLS"
        && e.src == "fn:demo::a"
        && e.dst == "fn:demo::b"
        && e.source_path.as_deref() == Some("src/lib.rs")
        && e.source_line == Some(1)
    }));
  }
}
