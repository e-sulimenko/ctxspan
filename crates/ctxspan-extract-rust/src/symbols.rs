use std::collections::HashSet;

use ctxspan_core::{line_number, Edge, Node};
use tree_sitter::{Node as TsNode, Tree};

use crate::module::{mod_id, symbol_id};

pub const CONFIDENCE: f32 = 0.95;

pub struct SymbolExtract {
  pub nodes: Vec<Node>,
  pub edges: Vec<Edge>,
  pub impl_fn_ids: HashSet<String>,
}

pub fn extract_symbols(
  source: &str,
  tree: &Tree,
  crate_name: &str,
  mod_segments: &[String],
  file_path: &str,
  parent_mod_id: &str,
) -> SymbolExtract {
  let mut out = SymbolExtract {
    nodes: Vec::new(),
    edges: Vec::new(),
    impl_fn_ids: HashSet::new(),
  };
  walk_node(
    tree.root_node(),
    source,
    crate_name,
    mod_segments,
    file_path,
    parent_mod_id,
    mod_segments,
    None,
    &mut out,
  );
  out
}

fn walk_node(
  node: TsNode,
  source: &str,
  crate_name: &str,
  file_mod_segments: &[String],
  file_path: &str,
  parent_mod_id: &str,
  current_mod_segments: &[String],
  impl_ty: Option<&str>,
  out: &mut SymbolExtract,
) {
  match node.kind() {
    "function_item" => {
      if let Some(name) = field_name(node, source, "name") {
        let qual = match impl_ty {
          Some(ty) => format!("{ty}.{name}"),
          None => name,
        };
        let id = symbol_id("fn", crate_name, current_mod_segments, &qual);
        push_symbol(
          out,
          "fn",
          &qual,
          crate_name,
          current_mod_segments,
          file_path,
          parent_mod_id,
          line_number(node.start_position().row),
        );
        if impl_ty.is_some() {
          out.impl_fn_ids.insert(id);
        }
      }
    }
    "struct_item" => {
      if let Some(name) = field_name(node, source, "name") {
        push_symbol(
          out,
          "struct",
          &name,
          crate_name,
          current_mod_segments,
          file_path,
          parent_mod_id,
          line_number(node.start_position().row),
        );
      }
    }
    "enum_item" => {
      if let Some(name) = field_name(node, source, "name") {
        push_symbol(
          out,
          "enum",
          &name,
          crate_name,
          current_mod_segments,
          file_path,
          parent_mod_id,
          line_number(node.start_position().row),
        );
      }
    }
    "trait_item" => {
      if let Some(name) = field_name(node, source, "name") {
        push_symbol(
          out,
          "trait",
          &name,
          crate_name,
          current_mod_segments,
          file_path,
          parent_mod_id,
          line_number(node.start_position().row),
        );
      }
    }
    "impl_item" => {
      if let Some(name) = impl_type_name(node, source) {
        push_symbol(
          out,
          "impl",
          &name,
          crate_name,
          current_mod_segments,
          file_path,
          parent_mod_id,
          line_number(node.start_position().row),
        );
      }
    }
    "mod_item" if node.child_by_field_name("body").is_some() => {
      if let Some(name) = field_name(node, source, "name") {
        let mut child_mod = current_mod_segments.to_vec();
        child_mod.push(name.clone());
        let child_mod_id = mod_id(crate_name, &child_mod);
        out.nodes.push(Node {
          id: child_mod_id.clone(),
          kind: "mod".to_owned(),
          name: Some(name),
          path: Some(file_path.to_owned()),
          line: Some(line_number(node.start_position().row)),
        });
        out.edges.push(defines_edge(&child_mod_id, parent_mod_id));

        let body = node.child_by_field_name("body").unwrap();
        for i in 0..body.named_child_count() {
          walk_node(
            body.named_child(i).unwrap(),
            source,
            crate_name,
            file_mod_segments,
            file_path,
            &child_mod_id,
            &child_mod,
            impl_ty,
            out,
          );
        }
      }
      return;
    }
    _ => {}
  }

  let child_impl_owned = if node.kind() == "impl_item" {
    impl_type_name(node, source)
  } else {
    None
  };
  let child_impl_ty = if node.kind() == "function_item" {
    None
  } else {
    child_impl_owned.as_deref().or(impl_ty)
  };

  for i in 0..node.named_child_count() {
    let child = node.named_child(i).unwrap();
    if node.kind() == "mod_item" && node.child_by_field_name("body").is_some() {
      continue;
    }
    walk_node(
      child,
      source,
      crate_name,
      file_mod_segments,
      file_path,
      parent_mod_id,
      current_mod_segments,
      child_impl_ty,
      out,
    );
  }
}

fn push_symbol(
  out: &mut SymbolExtract,
  kind: &str,
  name: &str,
  crate_name: &str,
  mod_segments: &[String],
  file_path: &str,
  parent_mod_id: &str,
  line: u32,
) {
  let id = symbol_id(kind, crate_name, mod_segments, name);
  out.nodes.push(Node {
    id: id.clone(),
    kind: kind.to_owned(),
    name: Some(name.to_owned()),
    path: Some(file_path.to_owned()),
    line: Some(line),
  });
  out.edges.push(defines_edge(&id, parent_mod_id));
}

fn defines_edge(dst: &str, src_mod: &str) -> Edge {
  Edge::new(src_mod, dst, "DEFINES", CONFIDENCE)
}

fn field_name(node: TsNode, source: &str, field: &str) -> Option<String> {
  node
    .child_by_field_name(field)
    .map(|n| node_text(n, source))
    .filter(|s| !s.is_empty())
}

pub(crate) fn impl_type_name(node: TsNode, source: &str) -> Option<String> {
  if let Some(type_node) = node.child_by_field_name("type") {
    return type_identifier_text(type_node, source);
  }
  for i in 0..node.named_child_count() {
    if let Some(name) = type_identifier_text(node.named_child(i)?, source) {
      return Some(name);
    }
  }
  None
}

fn type_identifier_text(node: TsNode, source: &str) -> Option<String> {
  match node.kind() {
    "type_identifier" | "identifier" => {
      let text = node_text(node, source);
      if text.is_empty() {
        None
      } else {
        Some(text)
      }
    }
    "generic_type" | "scoped_type_identifier" | "type_arguments" => {
      for i in 0..node.named_child_count() {
        if let Some(name) = type_identifier_text(node.named_child(i)?, source) {
          return Some(name);
        }
      }
      None
    }
    _ => None,
  }
}

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::parse;

  #[test]
  fn extracts_function_and_defines() {
    let source = "pub fn greet() {}";
    let tree = parse::parse_source(source).unwrap();
    let out = extract_symbols(source, &tree, "demo", &[], "src/lib.rs", "mod:demo");
    assert!(out
      .nodes
      .iter()
      .any(|n| n.id == "fn:demo::greet" && n.line == Some(1)));
    assert!(out
      .edges
      .iter()
      .any(|e| { e.kind == "DEFINES" && e.src == "mod:demo" && e.dst == "fn:demo::greet" }));
  }

  #[test]
  fn records_impl_method_fn_ids() {
    let source = "struct G;\nimpl Drop for G { fn drop(&mut self) {} }\nfn uses() {}";
    let tree = parse::parse_source(source).unwrap();
    let out = extract_symbols(source, &tree, "demo", &[], "src/lib.rs", "mod:demo");
    assert!(out.impl_fn_ids.contains("fn:demo::G.drop"));
    assert!(!out.impl_fn_ids.contains("fn:demo::drop"));
    assert!(!out.impl_fn_ids.contains("fn:demo::uses"));
    assert!(out
      .nodes
      .iter()
      .any(|n| n.id == "fn:demo::G.drop" && n.name.as_deref() == Some("G.drop")));
  }
}
