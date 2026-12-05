mod parse;

use std::collections::{HashMap, HashSet};
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::parse::{is_ts_file, parse_source};

pub const CONFIDENCE: f32 = 0.80;

#[derive(Debug, Default, Clone, Copy)]
pub struct ReduxExtractor;

impl Extractor for ReduxExtractor {
  fn name(&self) -> &str {
    "redux"
  }

  fn files_of_interest(&self, files: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    files
      .iter()
      .filter(|path| is_ts_file(path))
      .cloned()
      .collect()
  }

  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
    let repo_root = ctx
      .repo_root
      .canonicalize()
      .unwrap_or_else(|_| ctx.repo_root.clone());

    let known_fn_ids: HashSet<String> = ctx
      .seed_nodes
      .iter()
      .filter(|n| n.kind == "fn" || n.kind == "component")
      .map(|n| n.id.clone())
      .collect();

    let ts_files: Vec<std::path::PathBuf> = ctx
      .files
      .iter()
      .filter(|relative| is_ts_file(relative))
      .cloned()
      .collect();
    let parsed: Vec<(String, String, tree_sitter::Tree)> =
      ctx.map_files(&ts_files, |_, relative| {
        let absolute = repo_root.join(relative);
        let source =
          fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
        let file_path = relative.to_string_lossy().replace('\\', "/");
        let tree = parse_source(&source, &file_path)?;
        Ok((file_path, source, tree))
      })?;

    let mut slice_lines: HashMap<String, u32> = HashMap::new();
    for (_file_path, source, tree) in &parsed {
      collect_slice_names(tree.root_node(), source, &mut slice_lines);
    }

    let mut nodes = Vec::new();
    for (name, line) in &slice_lines {
      push_named(&mut nodes, &slice_id(name), "slice", name, "", Some(*line));
    }

    let mut edges = Vec::new();
    for (file_path, source, tree) in &parsed {
      collect_selector_reads(
        tree.root_node(),
        source,
        file_path,
        &known_fn_ids,
        &mut nodes,
        &mut edges,
      );
    }

    Ok(ExtractResult { nodes, edges })
  }
}

fn slice_id(name: &str) -> String {
  format!("slice:{name}")
}

fn collect_slice_names(node: TsNode, source: &str, lines: &mut HashMap<String, u32>) {
  if node.kind() == "call_expression" {
    if let Some((name, line)) = create_slice_site(node, source) {
      if is_slice_name(&name) {
        lines.entry(name).or_insert(line);
      }
    } else if let Some(keys) = reducer_map_sites(node, source) {
      for (name, line) in keys {
        if is_slice_name(&name) {
          lines.entry(name).or_insert(line);
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_slice_names(node.named_child(i).unwrap(), source, lines);
  }
}

fn create_slice_site(node: TsNode, source: &str) -> Option<(String, u32)> {
  let function = node.child_by_field_name("function")?;
  if callee_identifier(function, source)?.as_str() != "createSlice" {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  let first = unwrap_ts(args.named_child(0)?);
  if first.kind() != "object" {
    return None;
  }
  let value = unwrap_ts(object_prop(first, source, "name")?);
  let name = string_literal_text(value, source)?;
  Some((name, line_number(value.start_position().row)))
}

fn reducer_map_sites(node: TsNode, source: &str) -> Option<Vec<(String, u32)>> {
  let function = node.child_by_field_name("function")?;
  let callee = callee_identifier(function, source)?;
  if callee != "combineReducers" && callee != "configureStore" {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  let first = unwrap_ts(args.named_child(0)?);
  let obj = if callee == "configureStore" {
    if first.kind() != "object" {
      return None;
    }
    unwrap_ts(object_prop(first, source, "reducer")?)
  } else {
    first
  };
  if obj.kind() != "object" {
    return None;
  }
  let mut names = Vec::new();
  for i in 0..obj.named_child_count() {
    let pair = obj.named_child(i).unwrap();
    if pair.kind() != "pair" && pair.kind() != "shorthand_property_identifier" {
      continue;
    }
    if pair.kind() == "shorthand_property_identifier" {
      let key = node_text(pair, source);
      if is_slice_name(&key) {
        names.push((key, line_number(pair.start_position().row)));
      }
      continue;
    }
    let Some(key) = pair.child_by_field_name("key") else {
      continue;
    };
    let key_text = object_key_text(key, source);
    if is_slice_name(&key_text) {
      names.push((key_text, line_number(key.start_position().row)));
    }
  }
  if names.is_empty() {
    None
  } else {
    Some(names)
  }
}

fn collect_selector_reads(
  node: TsNode,
  source: &str,
  file_path: &str,
  known_ids: &HashSet<String>,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some((slice, line)) = use_selector_slice(node, source) {
      if let Some(src) = enclosing_caller_id(node, source, file_path, known_ids) {
        let dst = slice_id(&slice);
        push_named(nodes, &dst, "slice", &slice, file_path, Some(line));
        push_edge(edges, &src, &dst, "READS", CONFIDENCE, file_path, line);
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_selector_reads(
      node.named_child(i).unwrap(),
      source,
      file_path,
      known_ids,
      nodes,
      edges,
    );
  }
}

/// `useSelector((state) => state.counter…)` → `counter` (first member after the param).
fn use_selector_slice(node: TsNode, source: &str) -> Option<(String, u32)> {
  let function = node.child_by_field_name("function")?;
  if callee_identifier(function, source)?.as_str() != "useSelector" {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  let first = unwrap_ts(args.named_child(0)?);
  let param = selector_param_name(first, source)?;
  first_state_member(first, source, &param)
}

fn selector_param_name(fn_node: TsNode, source: &str) -> Option<String> {
  match fn_node.kind() {
    "arrow_function" | "function" | "function_expression" => {
      if let Some(p) = fn_node.child_by_field_name("parameter") {
        return ident_or_required(p, source);
      }
      let params = fn_node.child_by_field_name("parameters")?;
      let first = params.named_child(0)?;
      ident_or_required(first, source)
    }
    _ => None,
  }
}

fn ident_or_required(node: TsNode, source: &str) -> Option<String> {
  let node = unwrap_ts(node);
  match node.kind() {
    "identifier" | "required_parameter" => {
      if node.kind() == "identifier" {
        Some(node_text(node, source))
      } else {
        node
          .named_child(0)
          .filter(|n| n.kind() == "identifier")
          .map(|n| node_text(n, source))
      }
    }
    _ => None,
  }
}

fn first_state_member(node: TsNode, source: &str, param: &str) -> Option<(String, u32)> {
  if node.kind() == "member_expression" {
    let object = node.child_by_field_name("object")?;
    let property = node.child_by_field_name("property")?;
    if object.kind() == "identifier" && node_text(object, source) == param {
      let name = node_text(property, source);
      if is_slice_name(&name) {
        return Some((name, line_number(property.start_position().row)));
      }
    }
    if let Some(found) = first_state_member(object, source, param) {
      return Some(found);
    }
  }
  for i in 0..node.named_child_count() {
    if let Some(found) = first_state_member(node.named_child(i).unwrap(), source, param) {
      return Some(found);
    }
  }
  None
}

fn enclosing_caller_id(
  mut node: TsNode,
  source: &str,
  file_path: &str,
  known_ids: &HashSet<String>,
) -> Option<String> {
  while let Some(parent) = node.parent() {
    node = parent;
    match node.kind() {
      "function_declaration" | "generator_function_declaration" => {
        let name = field_name(node, source, "name")?;
        if let Some(id) = pick_caller(file_path, &name, known_ids) {
          return Some(id);
        }
      }
      "variable_declarator" => {
        let Some(name_node) = node.child_by_field_name("name") else {
          continue;
        };
        if name_node.kind() != "identifier" {
          continue;
        }
        let Some(value) = node.child_by_field_name("value") else {
          continue;
        };
        if !is_function_like(value) {
          continue;
        }
        let name = node_text(name_node, source);
        if let Some(id) = pick_caller(file_path, &name, known_ids) {
          return Some(id);
        }
      }
      _ => {}
    }
  }
  None
}

fn pick_caller(file_path: &str, name: &str, known_ids: &HashSet<String>) -> Option<String> {
  let fn_id = format!("fn:{file_path}#{name}");
  if known_ids.contains(&fn_id) {
    return Some(fn_id);
  }
  let component_id = format!("component:{file_path}#{name}");
  if known_ids.contains(&component_id) {
    return Some(component_id);
  }
  None
}

fn is_function_like(node: TsNode) -> bool {
  matches!(
    node.kind(),
    "arrow_function" | "function" | "function_expression" | "generator_function"
  )
}

fn callee_identifier(function: TsNode, source: &str) -> Option<String> {
  match function.kind() {
    "identifier" => Some(node_text(function, source)).filter(|s| !s.is_empty()),
    "member_expression" => function
      .child_by_field_name("property")
      .map(|n| node_text(n, source))
      .filter(|s| !s.is_empty()),
    _ => None,
  }
}

fn object_prop<'a>(obj: TsNode<'a>, source: &str, key: &str) -> Option<TsNode<'a>> {
  for i in 0..obj.named_child_count() {
    let pair = obj.named_child(i).unwrap();
    if pair.kind() != "pair" {
      continue;
    }
    let Some(k) = pair.child_by_field_name("key") else {
      continue;
    };
    if object_key_text(k, source) != key {
      continue;
    }
    return pair.child_by_field_name("value");
  }
  None
}

fn object_key_text(node: TsNode, source: &str) -> String {
  let text = node_text(node, source);
  text
    .trim_matches(|c| c == '"' || c == '\'' || c == '`')
    .to_owned()
}

fn unwrap_ts(mut node: TsNode) -> TsNode {
  loop {
    match node.kind() {
      "as_expression" | "type_assertion" | "parenthesized_expression" | "satisfies_expression" => {
        if let Some(inner) = node
          .child_by_field_name("value")
          .or_else(|| node.named_child(0))
        {
          node = inner;
          continue;
        }
      }
      _ => {}
    }
    break;
  }
  node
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
      let text = node_text(node, source);
      if text.len() >= 2 {
        Some(text[1..text.len() - 1].to_owned())
      } else {
        None
      }
    }
    _ => None,
  }
}

fn field_name(node: TsNode, source: &str, field: &str) -> Option<String> {
  node
    .child_by_field_name(field)
    .map(|n| node_text(n, source))
    .filter(|s| !s.is_empty())
}

fn is_slice_name(name: &str) -> bool {
  !name.is_empty()
    && name
      .chars()
      .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    && name
      .chars()
      .next()
      .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
}

fn push_named(
  nodes: &mut Vec<Node>,
  id: &str,
  kind: &str,
  name: &str,
  path: &str,
  line: Option<u32>,
) {
  if nodes.iter().any(|n| n.id == id) {
    return;
  }
  nodes.push(Node {
    id: id.to_owned(),
    kind: kind.to_owned(),
    name: Some(name.to_owned()),
    path: if path.is_empty() {
      None
    } else {
      Some(path.to_owned())
    },
    line,
  });
}

fn push_edge(
  edges: &mut Vec<Edge>,
  src: &str,
  dst: &str,
  kind: &str,
  confidence: f32,
  file_path: &str,
  line: u32,
) {
  if edges
    .iter()
    .any(|e| e.src == src && e.dst == dst && e.kind == kind)
  {
    return;
  }
  edges.push(Edge::new(src, dst, kind, confidence).observed(file_path, line));
}

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;

  fn extract_with_seed(files: &[(&str, &str)], seed: &[Node]) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-redux-{}-{}",
      std::process::id(),
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    for (rel, content) in files {
      let path = tmp.join(rel);
      if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
      }
      std::fs::write(path, content).unwrap();
    }
    let ctx = ExtractContext::with_seed(
      &tmp,
      files.iter().map(|(rel, _)| PathBuf::from(*rel)).collect(),
      seed.to_vec(),
      Vec::new(),
    );
    let result = ReduxExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  fn fn_node(id: &str, path: &str, name: &str) -> Node {
    Node {
      id: id.to_owned(),
      kind: "fn".to_owned(),
      name: Some(name.to_owned()),
      path: Some(path.to_owned()),
      line: None,
    }
  }

  #[test]
  fn create_slice_and_use_selector() {
    let result = extract_with_seed(
      &[
        (
          "src/slice.ts",
          "import { createSlice } from '@reduxjs/toolkit';\nexport const counterSlice = createSlice({ name: 'counter', initialState: { n: 0 }, reducers: {} });\n",
        ),
        (
          "src/Counter.tsx",
          "import { useSelector } from 'react-redux';\nexport function Counter() {\n  const n = useSelector((state) => state.counter.n);\n  return n;\n}\n",
        ),
      ],
      &[fn_node(
        "fn:src/Counter.tsx#Counter",
        "src/Counter.tsx",
        "Counter",
      )],
    );
    assert!(result.nodes.iter().any(|n| n.id == "slice:counter"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS" && e.src == "fn:src/Counter.tsx#Counter" && e.dst == "slice:counter"
    }));
  }

  #[test]
  fn classic_combine_reducers_and_use_selector() {
    let result = extract_with_seed(
      &[
        (
          "src/store.ts",
          "import { combineReducers } from 'redux';\nexport const root = combineReducers({ counter: (s) => s, router: (s) => s });\n",
        ),
        (
          "src/ReduxCounter.tsx",
          "import { useSelector } from 'react-redux';\nconst ReduxCounter = () => {\n  const reduxCount = useSelector((state: any) => state.counter.reduxCount);\n  return reduxCount;\n};\n",
        ),
      ],
      &[fn_node(
        "fn:src/ReduxCounter.tsx#ReduxCounter",
        "src/ReduxCounter.tsx",
        "ReduxCounter",
      )],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:src/ReduxCounter.tsx#ReduxCounter"
        && e.dst == "slice:counter"
    }));
  }
}
