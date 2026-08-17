use std::collections::HashSet;

use ctxspan_core::Edge;
use tree_sitter::{Node as TsNode, Tree};

use crate::resolve::{filter_existing_targets, import_targets, resolve_in_crate, RustPath};
use crate::symbols::CONFIDENCE;

pub struct ImportExtract {
  pub edges: Vec<Edge>,
}

pub fn extract_imports(
  source: &str,
  tree: &Tree,
  crate_name: &str,
  mod_segments: &[String],
  parent_mod_id: &str,
  known_ids: &HashSet<String>,
) -> ImportExtract {
  let mut edges = Vec::new();
  collect_imports(
    tree.root_node(),
    source,
    crate_name,
    mod_segments,
    parent_mod_id,
    known_ids,
    &mut edges,
  );
  ImportExtract { edges }
}

fn collect_imports(
  node: TsNode,
  source: &str,
  crate_name: &str,
  mod_segments: &[String],
  parent_mod_id: &str,
  known_ids: &HashSet<String>,
  edges: &mut Vec<Edge>,
) {
  match node.kind() {
    "mod_item" if node.child_by_field_name("body").is_none() => {
      if let Some(name) = field_name(node, source, "name") {
        let mut child_mod = mod_segments.to_vec();
        child_mod.push(name);
        let dst = format!("mod:{crate_name}::{}", child_mod.join("::"));
        if known_ids.contains(&dst) {
          edges.push(import_edge(parent_mod_id, &dst));
        }
      }
    }
    "use_declaration" => {
      for i in 0..node.named_child_count() {
        let child = node.named_child(i).unwrap();
        if child.kind() == "visibility_modifier" {
          continue;
        }
        collect_use_tree(
          child,
          source,
          crate_name,
          mod_segments,
          parent_mod_id,
          known_ids,
          edges,
        );
      }
    }
    _ => {}
  }

  for i in 0..node.named_child_count() {
    collect_imports(
      node.named_child(i).unwrap(),
      source,
      crate_name,
      mod_segments,
      parent_mod_id,
      known_ids,
      edges,
    );
  }
}

fn collect_use_tree(
  node: TsNode,
  source: &str,
  crate_name: &str,
  mod_segments: &[String],
  parent_mod_id: &str,
  known_ids: &HashSet<String>,
  edges: &mut Vec<Edge>,
) {
  match node.kind() {
    "use_list" => {
      for i in 0..node.named_child_count() {
        collect_use_tree(
          node.named_child(i).unwrap(),
          source,
          crate_name,
          mod_segments,
          parent_mod_id,
          known_ids,
          edges,
        );
      }
    }
    "use_as_clause" | "use_tree" | "scoped_use_list" => {
      if let Some((prefix, segments)) = parse_use_path(node, source) {
        add_import_from_path(
          prefix.as_deref(),
          &segments,
          crate_name,
          mod_segments,
          parent_mod_id,
          known_ids,
          edges,
        );
      }
    }
    "use_wildcard" => {}
    _ => {
      if let Some((prefix, segments)) = parse_use_path(node, source) {
        add_import_from_path(
          prefix.as_deref(),
          &segments,
          crate_name,
          mod_segments,
          parent_mod_id,
          known_ids,
          edges,
        );
      }
    }
  }
}

fn add_import_from_path(
  prefix: Option<&str>,
  segments: &[String],
  crate_name: &str,
  mod_segments: &[String],
  parent_mod_id: &str,
  known_ids: &HashSet<String>,
  edges: &mut Vec<Edge>,
) {
  if segments.is_empty() {
    return;
  }
  let path = RustPath::from_segments(segments.to_vec());
  let Some(resolved) = resolve_in_crate(mod_segments, &path, prefix) else {
    return;
  };
  let candidates = import_targets(crate_name, &resolved);
  for dst in filter_existing_targets(candidates, known_ids) {
    if !edges
      .iter()
      .any(|e| e.src == parent_mod_id && e.dst == dst && e.kind == "IMPORTS")
    {
      edges.push(import_edge(parent_mod_id, &dst));
    }
  }
}

fn parse_use_path(node: TsNode, source: &str) -> Option<(Option<String>, Vec<String>)> {
  match node.kind() {
    "identifier" | "crate" | "super" | "self" => {
      let name = node_text(node, source);
      Some((Some(name), Vec::new()))
    }
    "scoped_identifier" => {
      let path = node.child_by_field_name("path")?;
      let name = node.child_by_field_name("name")?;
      let (prefix, mut segments) = parse_use_path(path, source)?;
      segments.push(node_text(name, source));
      Some((prefix, segments))
    }
    "use_as_clause" => {
      let path = node.child_by_field_name("path")?;
      parse_use_path(path, source)
    }
    "scoped_use_list" => {
      if let Some(path) = node.child_by_field_name("path") {
        if let Some((prefix, segments)) = parse_use_path(path, source) {
          if let Some(list) = node.child_by_field_name("list") {
            for i in 0..list.named_child_count() {
              if let Some((_, tail)) = parse_use_path(list.named_child(i)?, source) {
                let mut combined = segments.clone();
                combined.extend(tail);
                return Some((prefix.clone(), combined));
              }
            }
          }
          return Some((prefix, segments));
        }
      }
      None
    }
    "use_tree" => {
      let path = node.child_by_field_name("path")?;
      parse_use_path(path, source)
    }
    "use_list" => {
      let mut all = Vec::new();
      let mut prefix = None;
      for i in 0..node.named_child_count() {
        if let Some((p, segs)) = parse_use_path(node.named_child(i)?, source) {
          prefix = p.or(prefix);
          all.extend(segs);
        }
      }
      if all.is_empty() {
        None
      } else {
        Some((prefix, all))
      }
    }
    _ => None,
  }
}

fn import_edge(src: &str, dst: &str) -> Edge {
  Edge {
    src: src.to_owned(),
    dst: dst.to_owned(),
    kind: "IMPORTS".to_owned(),
    confidence: CONFIDENCE,
  }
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
  use std::collections::HashSet;

  #[test]
  fn skips_external_use() {
    let source = "use std::io;";
    let tree = parse::parse_source(source).unwrap();
    let known = HashSet::new();
    let out = extract_imports(source, &tree, "demo", &[], "mod:demo", &known);
    assert!(out.edges.is_empty());
  }
}
