use std::collections::HashSet;
use std::path::PathBuf;

use ctxspan_core::{line_number, Edge, Node};

use crate::ids::{
  class_id, fn_id, mod_id_from_file_path, parse_package_name, pkg_id, resolve_module_file,
};
use crate::tsconfig::TsconfigIndex;

pub const CONFIDENCE: f32 = 0.90;

pub struct ImportExtract {
  pub nodes: Vec<Node>,
  pub edges: Vec<Edge>,
}

pub fn extract_imports(
  source: &str,
  tree: &tree_sitter::Tree,
  file_path: &str,
  mod_node_id: &str,
  known_ids: &HashSet<String>,
  indexed_files: &[PathBuf],
  tsconfig: &TsconfigIndex,
) -> ImportExtract {
  let mut nodes = Vec::new();
  let mut edges = Vec::new();
  collect_imports(
    tree.root_node(),
    source,
    file_path,
    mod_node_id,
    known_ids,
    indexed_files,
    tsconfig,
    &mut nodes,
    &mut edges,
  );
  ImportExtract { nodes, edges }
}

fn collect_imports(
  node: tree_sitter::Node,
  source: &str,
  file_path: &str,
  mod_node_id: &str,
  known_ids: &HashSet<String>,
  indexed_files: &[PathBuf],
  tsconfig: &TsconfigIndex,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  match node.kind() {
    "import_statement" => {
      if let Some(specifier) = import_specifier(node, source) {
        push_import_edges(
          mod_node_id,
          file_path,
          &specifier,
          node,
          import_source_line(node),
          source,
          known_ids,
          indexed_files,
          tsconfig,
          nodes,
          edges,
        );
      }
    }
    "export_statement" => {
      if let Some(source_node) = node.child_by_field_name("source") {
        if let Some(specifier) = string_literal_text(source_node, source) {
          push_import_edges(
            mod_node_id,
            file_path,
            &specifier,
            node,
            line_number(source_node.start_position().row),
            source,
            known_ids,
            indexed_files,
            tsconfig,
            nodes,
            edges,
          );
        }
      }
    }
    "call_expression" => {
      if let Some(specifier) = require_specifier(node, source) {
        push_require_imports(
          mod_node_id,
          file_path,
          &specifier,
          node,
          known_ids,
          indexed_files,
          tsconfig,
          &require_binding_names(node, source),
          nodes,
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
      file_path,
      mod_node_id,
      known_ids,
      indexed_files,
      tsconfig,
      nodes,
      edges,
    );
  }
}

fn import_source_line(node: tree_sitter::Node) -> u32 {
  node
    .child_by_field_name("source")
    .map(|source| line_number(source.start_position().row))
    .unwrap_or_else(|| line_number(node.start_position().row))
}

fn push_import_edges(
  mod_node_id: &str,
  file_path: &str,
  specifier: &str,
  import_node: tree_sitter::Node,
  line: u32,
  source: &str,
  known_ids: &HashSet<String>,
  indexed_files: &[PathBuf],
  tsconfig: &TsconfigIndex,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  let module_path = crate::ids::resolve_relative_module(file_path, specifier)
    .or_else(|| tsconfig.resolve_alias(file_path, specifier, indexed_files));

  if let Some(module_path) = module_path {
    push_resolved_file_imports(
      mod_node_id,
      &module_path,
      import_node,
      file_path,
      line,
      source,
      known_ids,
      indexed_files,
      edges,
    );
    return;
  }

  if let Some(name) = parse_package_name(specifier) {
    let id = pkg_id(name);
    if !nodes.iter().any(|n| n.id == id) {
      nodes.push(Node {
        id: id.clone(),
        kind: "pkg".to_owned(),
        name: Some(name.to_owned()),
        path: None,
        line: Some(line),
      });
    }
    push_import_edge(edges, mod_node_id, &id, file_path, line);
  }
}

fn require_specifier(node: tree_sitter::Node, source: &str) -> Option<String> {
  let function = node.child_by_field_name("function")?;
  if function.kind() != "identifier" || node_text(function, source) != "require" {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  args
    .named_child(0)
    .and_then(|arg| string_literal_text(arg, source))
    .filter(|specifier| !specifier.is_empty())
}

fn require_binding_names(node: tree_sitter::Node, source: &str) -> Vec<String> {
  let mut current = node;
  while let Some(parent) = current.parent() {
    match parent.kind() {
      "member_expression" | "parenthesized_expression" | "as_expression" => current = parent,
      "variable_declarator" => {
        let mut names = Vec::new();
        if let Some(name) = parent.child_by_field_name("name") {
          collect_binding_names(name, source, &mut names);
        }
        return names;
      }
      _ => break,
    }
  }
  Vec::new()
}

fn collect_binding_names(node: tree_sitter::Node, source: &str, names: &mut Vec<String>) {
  match node.kind() {
    "identifier" => {
      let name = node_text(node, source);
      if !name.is_empty() {
        names.push(name);
      }
    }
    "object_pattern" => {
      for i in 0..node.named_child_count() {
        let child = node.named_child(i).unwrap();
        match child.kind() {
          "shorthand_property_identifier_pattern" => {
            let name = node_text(child, source);
            if !name.is_empty() {
              names.push(name);
            }
          }
          "pair_pattern" | "object_assignment_pattern" => {
            if let Some(key) = child.child_by_field_name("key") {
              let name = node_text(key, source);
              if !name.is_empty() {
                names.push(name);
              }
            }
          }
          "rest_pattern" => {
            if let Some(inner) = child.named_child(0) {
              collect_binding_names(inner, source, names);
            }
          }
          _ => collect_binding_names(child, source, names),
        }
      }
    }
    "array_pattern" | "rest_pattern" => {
      for i in 0..node.named_child_count() {
        collect_binding_names(node.named_child(i).unwrap(), source, names);
      }
    }
    _ => {}
  }
}

fn push_require_imports(
  mod_node_id: &str,
  file_path: &str,
  specifier: &str,
  require_node: tree_sitter::Node,
  known_ids: &HashSet<String>,
  indexed_files: &[PathBuf],
  tsconfig: &TsconfigIndex,
  names: &[String],
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  let line = line_number(require_node.start_position().row);
  let module_path = crate::ids::resolve_relative_module(file_path, specifier)
    .or_else(|| tsconfig.resolve_alias(file_path, specifier, indexed_files));

  if let Some(module_path) = module_path {
    let Some(target_file) = resolve_module_file(&module_path, indexed_files) else {
      return;
    };
    let target_mod_id = mod_id_from_file_path(&target_file);
    if known_ids.contains(&target_mod_id) {
      push_import_edge(edges, mod_node_id, &target_mod_id, file_path, line);
    }
    for name in names {
      let candidate = fn_id(&target_file, name);
      if known_ids.contains(&candidate) {
        push_import_edge(edges, mod_node_id, &candidate, file_path, line);
        continue;
      }
      let class_candidate = class_id(&target_file, name);
      if known_ids.contains(&class_candidate) {
        push_import_edge(edges, mod_node_id, &class_candidate, file_path, line);
      }
    }
    return;
  }

  if let Some(name) = parse_package_name(specifier) {
    let id = pkg_id(name);
    if !nodes.iter().any(|n| n.id == id) {
      nodes.push(Node {
        id: id.clone(),
        kind: "pkg".to_owned(),
        name: Some(name.to_owned()),
        path: None,
        line: Some(line),
      });
    }
    push_import_edge(edges, mod_node_id, &id, file_path, line);
  }
}

fn push_resolved_file_imports(
  mod_node_id: &str,
  module_path: &str,
  import_node: tree_sitter::Node,
  file_path: &str,
  line: u32,
  source: &str,
  known_ids: &HashSet<String>,
  indexed_files: &[PathBuf],
  edges: &mut Vec<Edge>,
) {
  let target_file = match resolve_module_file(module_path, indexed_files) {
    Some(path) => path,
    None => return,
  };

  let target_mod_id = mod_id_from_file_path(&target_file);
  if known_ids.contains(&target_mod_id) {
    push_import_edge(edges, mod_node_id, &target_mod_id, file_path, line);
  }

  let names = imported_names(import_node, source);
  if names.is_empty() && is_plain_star_export(import_node) {
    // `export * from './impl'` re-exports every named fn/class of the target
    // (not `default`). Sorted so incremental runs and goldens stay stable.
    let fn_prefix = format!("fn:{target_file}#");
    let class_prefix = format!("class:{target_file}#");
    let mut reexported: Vec<&String> = known_ids
      .iter()
      .filter(|id| {
        (id.starts_with(&fn_prefix) || id.starts_with(&class_prefix)) && !id.ends_with("#default")
      })
      .collect();
    reexported.sort();
    for id in reexported {
      push_import_edge(edges, mod_node_id, id, file_path, line);
    }
    return;
  }

  for name in names {
    let candidate = fn_id(&target_file, &name);
    if known_ids.contains(&candidate) {
      push_import_edge(edges, mod_node_id, &candidate, file_path, line);
      continue;
    }
    let class_candidate = class_id(&target_file, &name);
    if known_ids.contains(&class_candidate) {
      push_import_edge(edges, mod_node_id, &class_candidate, file_path, line);
    }
  }
}

/// `export * from './x'` (not `export {} from` and not `export * as ns from`).
fn is_plain_star_export(node: tree_sitter::Node) -> bool {
  if node.kind() != "export_statement" {
    return false;
  }
  for i in 0..node.named_child_count() {
    match node.named_child(i).unwrap().kind() {
      "export_clause" | "namespace_export" => return false,
      _ => {}
    }
  }
  true
}

fn imported_names(node: tree_sitter::Node, source: &str) -> Vec<String> {
  let mut names = Vec::new();
  collect_import_names(node, source, &mut names);
  names
}

fn collect_import_names(node: tree_sitter::Node, source: &str, names: &mut Vec<String>) {
  match node.kind() {
    "import_clause" | "named_imports" => collect_import_clause_names(node, source, names),
    // `export { x } from './mod'` — the barrel re-exports `x`, so the barrel
    // module itself imports the defining fn/class.
    "export_specifier" => {
      if let Some(name) = node.child_by_field_name("name") {
        names.push(node_text(name, source));
      } else if let Some(child) = node.named_child(0) {
        names.push(node_text(child, source));
      }
    }
    "import_statement" | "export_statement" => {
      for i in 0..node.named_child_count() {
        collect_import_names(node.named_child(i).unwrap(), source, names);
      }
    }
    _ => {
      for i in 0..node.named_child_count() {
        collect_import_names(node.named_child(i).unwrap(), source, names);
      }
    }
  }
}

fn collect_import_clause_names(node: tree_sitter::Node, source: &str, names: &mut Vec<String>) {
  match node.kind() {
    "identifier" => names.push(node_text(node, source)),
    "namespace_import" => {
      if let Some(name) = node.child_by_field_name("name") {
        names.push(node_text(name, source));
      }
    }
    "named_imports" => {
      for i in 0..node.named_child_count() {
        let child = node.named_child(i).unwrap();
        if child.kind() == "import_specifier" {
          if let Some(name) = child.child_by_field_name("name") {
            names.push(node_text(name, source));
          }
        }
      }
    }
    _ => {
      for i in 0..node.named_child_count() {
        collect_import_clause_names(node.named_child(i).unwrap(), source, names);
      }
    }
  }
}

fn import_specifier(node: tree_sitter::Node, source: &str) -> Option<String> {
  if let Some(source_node) = node.child_by_field_name("source") {
    return string_literal_text(source_node, source);
  }

  for i in 0..node.named_child_count() {
    let child = node.named_child(i).unwrap();
    if child.kind() == "_from_clause" {
      if let Some(source_node) = child.child_by_field_name("source") {
        return string_literal_text(source_node, source);
      }
    }
    if let Some(spec) = import_specifier(child, source) {
      return Some(spec);
    }
  }

  None
}

fn string_literal_text(node: tree_sitter::Node, source: &str) -> Option<String> {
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
      let text = node_text(node, source);
      Some(unquote(&text))
    }
    "string_fragment" => Some(node_text(node, source)),
    _ => {
      let text = node_text(node, source);
      if (text.starts_with('"') && text.ends_with('"'))
        || (text.starts_with('\'') && text.ends_with('\''))
      {
        return Some(unquote(&text));
      }
      None
    }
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

fn push_import_edge(edges: &mut Vec<Edge>, src: &str, dst: &str, file_path: &str, line: u32) {
  if edges
    .iter()
    .any(|e| e.src == src && e.dst == dst && e.kind == "IMPORTS")
  {
    return;
  }
  edges.push(Edge::new(src, dst, "IMPORTS", CONFIDENCE).observed(file_path, line));
}

fn node_text(node: tree_sitter::Node, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}
