mod ids;
mod parse;
mod query;
mod rust_parse;
mod schema;

use std::collections::HashSet;
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::ids::{column_id, mv_id, parse_qualified, table_id};
use crate::parse::{is_sql_file, is_ts_file, parse_source};
use crate::query::{parse_ch_query, READS, WRITES};
use crate::rust_parse::{is_rust_file, parse_rust_source};
use crate::schema::parse_ch_sql;

pub const CONFIDENCE_READS: f32 = 0.80;
pub const CONFIDENCE_WRITES: f32 = 0.85;
pub const CONFIDENCE_SCHEMA: f32 = 0.95;

#[derive(Debug, Default, Clone, Copy)]
pub struct ClickHouseExtractor;

impl Extractor for ClickHouseExtractor {
  fn name(&self) -> &str {
    "clickhouse"
  }

  fn files_of_interest(&self, files: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    files
      .iter()
      .filter(|path| is_sql_file(path) || is_ts_file(path) || is_rust_file(path))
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
      .filter(|n| n.kind == "fn")
      .map(|n| n.id.clone())
      .collect();

    let seed_fns: Vec<Node> = ctx
      .seed_nodes
      .iter()
      .filter(|n| n.kind == "fn")
      .cloned()
      .collect();

    let mut nodes = Vec::new();
    let mut edges = Vec::new();

    let ts_files: Vec<std::path::PathBuf> = ctx
      .files
      .iter()
      .filter(|relative| is_ts_file(relative))
      .cloned()
      .collect();
    let parsed_ts: Vec<(String, String, tree_sitter::Tree)> =
      ctx.map_files(&ts_files, |_, relative| {
        let absolute = repo_root.join(relative);
        let file_path = relative.to_string_lossy().replace('\\', "/");
        let source =
          fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
        let tree = parse_source(&source, &file_path)?;
        Ok((file_path, source, tree))
      })?;

    // SQL and Rust are emitted inline; TS is deferred exactly as before, so the
    // node order matches a sequential run.
    for relative in &ctx.files {
      if is_ts_file(relative) {
        continue;
      }
      let absolute = repo_root.join(relative);
      let file_path = relative.to_string_lossy().replace('\\', "/");
      if is_sql_file(relative) {
        let source =
          fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
        emit_sql(&source, &file_path, None, &mut nodes, &mut edges);
        continue;
      }
      if is_rust_file(relative) {
        let source =
          fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
        let tree = parse_rust_source(&source)?;
        collect_rust_ch(
          tree.root_node(),
          &source,
          &file_path,
          &seed_fns,
          &mut nodes,
          &mut edges,
        );
      }
    }

    let mut symbols = NameSymbols::default();
    for (_file_path, source, tree) in &parsed_ts {
      collect_name_symbols(tree.root_node(), source, &mut symbols);
    }

    for (file_path, source, tree) in &parsed_ts {
      collect_client_calls(
        tree.root_node(),
        source,
        file_path,
        &known_fn_ids,
        &symbols,
        &mut nodes,
        &mut edges,
      );
    }

    Ok(ExtractResult { nodes, edges })
  }
}

fn emit_sql(
  source: &str,
  file_path: &str,
  line: Option<u32>,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  let observed = line.map(|line| (file_path, line));
  let parsed = parse_ch_sql(source);
  for table in &parsed.tables {
    let tid = table_id(&table.db, &table.name);
    push_named(nodes, &tid, "ch_table", &table.name, file_path, line);
    for col in &table.columns {
      let cid = column_id(&table.db, &table.name, col);
      push_named(nodes, &cid, "ch_column", col, file_path, line);
      push_edge(edges, &tid, &cid, "CONTAINS", CONFIDENCE_SCHEMA, None);
    }
  }
  for view in &parsed.views {
    let vid = mv_id(&view.db, &view.name);
    push_named(nodes, &vid, "ch_mv", &view.name, file_path, line);
    for access in &view.sources {
      let kind = if access.kind == READS {
        "ch_table"
      } else {
        continue;
      };
      if let Some(name) = access.target_id.strip_prefix("ch_table:") {
        let short = name.rsplit('.').next().unwrap_or(name);
        push_named(nodes, &access.target_id, kind, short, file_path, line);
      }
      push_edge(
        edges,
        &vid,
        &access.target_id,
        access.kind,
        CONFIDENCE_READS,
        observed,
      );
    }
    if let Some((db, table)) = &view.dest {
      let tid = table_id(db, table);
      push_named(nodes, &tid, "ch_table", table, file_path, line);
      push_edge(edges, &vid, &tid, WRITES, CONFIDENCE_WRITES, observed);
    }
  }
}

#[derive(Debug, Default)]
struct NameSymbols {
  members: std::collections::HashMap<(String, String), Option<String>>,
}

impl NameSymbols {
  fn insert(&mut self, ty: String, member: String, value: String) {
    let key = (ty, member);
    match self.members.get(&key) {
      None => {
        self.members.insert(key, Some(value));
      }
      Some(Some(old)) if old == &value => {}
      Some(_) => {
        self.members.insert(key, None);
      }
    }
  }

  fn get(&self, ty: &str, member: &str) -> Option<&str> {
    self
      .members
      .get(&(ty.to_owned(), member.to_owned()))
      .and_then(|v| v.as_deref())
  }
}

fn collect_name_symbols(node: TsNode, source: &str, symbols: &mut NameSymbols) {
  match node.kind() {
    "enum_declaration" => collect_enum_members(node, source, symbols),
    "variable_declarator" => collect_const_object_members(node, source, symbols),
    _ => {}
  }
  for i in 0..node.named_child_count() {
    collect_name_symbols(node.named_child(i).unwrap(), source, symbols);
  }
}

fn collect_enum_members(node: TsNode, source: &str, symbols: &mut NameSymbols) {
  let Some(name) = node
    .child_by_field_name("name")
    .map(|n| node_text(n, source))
    .filter(|s| !s.is_empty())
  else {
    return;
  };
  let Some(body) = node.child_by_field_name("body") else {
    return;
  };
  for i in 0..body.named_child_count() {
    let member = body.named_child(i).unwrap();
    if let Some((member_name, value)) = enum_member_string(member, source) {
      symbols.insert(name.clone(), member_name, value);
    }
  }
}

fn enum_member_string(member: TsNode, source: &str) -> Option<(String, String)> {
  if !matches!(member.kind(), "enum_assignment" | "enum_member") {
    return None;
  }
  let member_name = member
    .child_by_field_name("name")
    .map(|n| node_text(n, source))
    .filter(|s| !s.is_empty())?;
  let value = member
    .child_by_field_name("value")
    .and_then(|v| string_literal_text(v, source))?;
  Some((member_name, value))
}

fn collect_const_object_members(node: TsNode, source: &str, symbols: &mut NameSymbols) {
  let Some(binding) = node.child_by_field_name("name") else {
    return;
  };
  if binding.kind() != "identifier" {
    return;
  }
  let name = node_text(binding, source);
  if name.is_empty() {
    return;
  }
  let Some(value) = node.child_by_field_name("value") else {
    return;
  };
  let value = unwrap_ts_value(value);
  if value.kind() != "object" {
    return;
  }
  for i in 0..value.named_child_count() {
    let pair = value.named_child(i).unwrap();
    if pair.kind() != "pair" {
      continue;
    }
    let Some(key) = pair.child_by_field_name("key") else {
      continue;
    };
    let key_text = node_text(key, source)
      .trim_matches(|c| c == '"' || c == '\'')
      .to_owned();
    if key_text.is_empty() {
      continue;
    }
    let Some(val) = pair.child_by_field_name("value") else {
      continue;
    };
    let Some(literal) = string_literal_text(unwrap_ts_value(val), source) else {
      continue;
    };
    symbols.insert(name.clone(), key_text, literal);
  }
}

fn unwrap_ts_value(mut node: TsNode) -> TsNode {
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

fn collect_client_calls(
  node: TsNode,
  source: &str,
  file_path: &str,
  known_fn_ids: &HashSet<String>,
  symbols: &NameSymbols,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    apply_call(node, source, file_path, known_fn_ids, symbols, nodes, edges);
  }
  for i in 0..node.named_child_count() {
    collect_client_calls(
      node.named_child(i).unwrap(),
      source,
      file_path,
      known_fn_ids,
      symbols,
      nodes,
      edges,
    );
  }
}

fn apply_call(
  node: TsNode,
  source: &str,
  file_path: &str,
  known_fn_ids: &HashSet<String>,
  symbols: &NameSymbols,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  let Some(method) = callee_method(node, source) else {
    return;
  };
  match method.as_str() {
    "insert" => {
      let Some((table, line)) = call_table_site(node, source, symbols) else {
        return;
      };
      let Some(caller) = enclosing_fn_id(node, source, file_path, known_fn_ids) else {
        return;
      };
      emit_table_write(&table, &caller, file_path, line, nodes, edges);
    }
    "query" | "command" | "exec" => {
      let Some((sql, line)) = call_sql_site(node, source) else {
        return;
      };
      let accesses = parse_ch_query(&sql);
      if accesses.is_empty() {
        emit_sql(&sql, file_path, Some(line), nodes, edges);
        return;
      }
      let Some(caller) = enclosing_fn_id(node, source, file_path, known_fn_ids) else {
        return;
      };
      for access in accesses {
        emit_access(
          &access.kind,
          &access.target_id,
          &caller,
          file_path,
          line,
          nodes,
          edges,
        );
      }
    }
    _ => {}
  }
}

fn call_table_site(node: TsNode, source: &str, symbols: &NameSymbols) -> Option<(String, u32)> {
  let args = node.child_by_field_name("arguments")?;
  let first = unwrap_ts_value(args.named_child(0)?);
  if first.kind() != "object" {
    return None;
  }
  let value = object_prop(first, source, "table")?;
  let site = unwrap_ts_value(value);
  let name = resolve_name(site, source, symbols)?;
  Some((name, line_number(site.start_position().row)))
}

fn call_sql_site(node: TsNode, source: &str) -> Option<(String, u32)> {
  let args = node.child_by_field_name("arguments")?;
  let first = unwrap_ts_value(args.named_child(0)?);
  if first.kind() != "object" {
    return None;
  }
  let value = object_prop(first, source, "query")?;
  let site = unwrap_ts_value(value);
  let sql = string_literal_text(site, source)?;
  Some((sql, line_number(site.start_position().row)))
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
    let key_text = node_text(k, source)
      .trim_matches(|c| c == '"' || c == '\'')
      .to_owned();
    if key_text == key {
      return pair.child_by_field_name("value");
    }
  }
  None
}

fn callee_method(node: TsNode, source: &str) -> Option<String> {
  let function = node.child_by_field_name("function")?;
  match function.kind() {
    "identifier" => Some(node_text(function, source)),
    "member_expression" => function
      .child_by_field_name("property")
      .map(|n| node_text(n, source)),
    _ => None,
  }
}

fn resolve_name(node: TsNode, source: &str, symbols: &NameSymbols) -> Option<String> {
  let node = unwrap_ts_value(node);
  if let Some(literal) = string_literal_text(node, source) {
    return Some(literal);
  }
  if node.kind() != "member_expression" {
    return None;
  }
  let object = node.child_by_field_name("object")?;
  let property = node.child_by_field_name("property")?;
  if object.kind() != "identifier" {
    return None;
  }
  symbols
    .get(&node_text(object, source), &node_text(property, source))
    .map(str::to_owned)
}

fn emit_table_write(
  table: &str,
  caller: &str,
  file_path: &str,
  line: u32,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  let Some((db, name)) = parse_qualified(table) else {
    return;
  };
  let tid = table_id(&db, &name);
  push_named(nodes, &tid, "ch_table", &name, file_path, Some(line));
  push_edge(
    edges,
    caller,
    &tid,
    WRITES,
    CONFIDENCE_WRITES,
    Some((file_path, line)),
  );
}

fn emit_access(
  kind: &str,
  target_id: &str,
  caller: &str,
  file_path: &str,
  line: u32,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  let (node_kind, name) = if let Some(rest) = target_id.strip_prefix("ch_table:") {
    ("ch_table", rest.rsplit('.').next().unwrap_or(rest))
  } else if let Some(rest) = target_id.strip_prefix("ch_column:") {
    ("ch_column", rest.rsplit('.').next().unwrap_or(rest))
  } else {
    return;
  };
  push_named(nodes, target_id, node_kind, name, file_path, Some(line));
  let confidence = if kind == READS {
    CONFIDENCE_READS
  } else {
    CONFIDENCE_WRITES
  };
  push_edge(
    edges,
    caller,
    target_id,
    kind,
    confidence,
    Some((file_path, line)),
  );
}

const RUST_CH_METHODS: &[&str] = &["query", "execute", "insert", "command", "exec"];

fn collect_rust_ch(
  node: TsNode,
  source: &str,
  file_path: &str,
  seed_fns: &[Node],
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if !file_looks_like_clickhouse_rs(source) {
    return;
  }
  walk_rust_ch(node, source, file_path, seed_fns, nodes, edges);
}

fn file_looks_like_clickhouse_rs(source: &str) -> bool {
  let upper = source.to_uppercase();
  source.contains("clickhouse::")
    || source.contains("use clickhouse")
    || upper.contains("MERGETREE")
}

fn walk_rust_ch(
  node: TsNode,
  source: &str,
  file_path: &str,
  seed_fns: &[Node],
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    apply_rust_ch_call(node, source, file_path, seed_fns, nodes, edges);
  }
  for i in 0..node.named_child_count() {
    walk_rust_ch(
      node.named_child(i).unwrap(),
      source,
      file_path,
      seed_fns,
      nodes,
      edges,
    );
  }
}

fn apply_rust_ch_call(
  node: TsNode,
  source: &str,
  file_path: &str,
  seed_fns: &[Node],
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  let Some(function) = node.child_by_field_name("function") else {
    return;
  };
  if !is_rust_ch_callee(function, source) {
    return;
  }
  let Some(args) = node.child_by_field_name("arguments") else {
    return;
  };
  let mut sql = None;
  for i in 0..args.named_child_count() {
    let arg = args.named_child(i).unwrap();
    if let Some(text) = rust_string_literal_text(arg, source) {
      sql = Some((text, line_number(arg.start_position().row)));
      break;
    }
  }
  let Some((sql, line)) = sql else {
    return;
  };
  let accesses = parse_ch_query(&sql);
  if accesses.is_empty() {
    emit_sql(&sql, file_path, Some(line), nodes, edges);
    return;
  }
  let Some(caller) = enclosing_rust_fn_id(node, source, file_path, seed_fns) else {
    emit_sql(&sql, file_path, Some(line), nodes, edges);
    return;
  };
  for access in accesses {
    emit_access(
      access.kind,
      &access.target_id,
      &caller,
      file_path,
      line,
      nodes,
      edges,
    );
  }
}

fn is_rust_ch_callee(node: TsNode, source: &str) -> bool {
  let name = match node.kind() {
    "identifier" => node_text(node, source),
    "field_expression" => node
      .child_by_field_name("field")
      .map(|n| node_text(n, source))
      .unwrap_or_default(),
    _ => return false,
  };
  RUST_CH_METHODS.contains(&name.as_str())
}

fn rust_string_literal_text(node: TsNode, source: &str) -> Option<String> {
  match node.kind() {
    "string_literal" => Some(unquote_rust(&node_text(node, source))),
    "raw_string_literal" => {
      let text = node_text(node, source);
      if let Some(rest) = text.strip_prefix('r') {
        let hashes = rest.chars().take_while(|c| *c == '#').count();
        let start = 1 + hashes;
        let end = text.len().saturating_sub(hashes);
        if end > start {
          return Some(text[start..end].to_owned());
        }
      }
      None
    }
    _ => None,
  }
}

fn unquote_rust(s: &str) -> String {
  let s = s.trim();
  if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
    return s[1..s.len() - 1].to_owned();
  }
  s.to_owned()
}

fn enclosing_rust_fn_id(
  mut node: TsNode,
  source: &str,
  file_path: &str,
  seed_fns: &[Node],
) -> Option<String> {
  while let Some(parent) = node.parent() {
    node = parent;
    if node.kind() != "function_item" {
      continue;
    }
    let name = node
      .child_by_field_name("name")
      .map(|n| node_text(n, source))?;
    return resolve_rust_fn(seed_fns, file_path, &name);
  }
  None
}

fn resolve_rust_fn(seed_fns: &[Node], file_path: &str, name: &str) -> Option<String> {
  let in_file: Vec<&Node> = seed_fns
    .iter()
    .filter(|n| n.path.as_deref() == Some(file_path) && rust_fn_matches(n, name))
    .collect();
  if in_file.len() == 1 {
    return Some(in_file[0].id.clone());
  }
  let matches: Vec<&Node> = seed_fns
    .iter()
    .filter(|n| rust_fn_matches(n, name))
    .collect();
  if matches.len() == 1 {
    Some(matches[0].id.clone())
  } else {
    None
  }
}

fn rust_fn_matches(node: &Node, short_name: &str) -> bool {
  let Some(full) = rust_fn_name(node) else {
    return false;
  };
  if full == short_name {
    return true;
  }
  full
    .rsplit_once('.')
    .map(|(_, n)| n == short_name)
    .unwrap_or(false)
}

fn rust_fn_name(node: &Node) -> Option<String> {
  if let Some(name) = node.name.clone() {
    return Some(name);
  }
  let id = node.id.strip_prefix("fn:")?;
  if let Some((_, name)) = id.rsplit_once('#') {
    return Some(name.to_owned());
  }
  id.rsplit("::").next().map(str::to_owned)
}

fn enclosing_fn_id(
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
        let id = fn_id(file_path, &name);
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
        if let Some(class_node) = node
          .parent()
          .and_then(|p| p.parent())
          .filter(|p| p.kind() == "class_declaration")
        {
          if let Some(class_name) = class_node
            .child_by_field_name("name")
            .map(|n| node_text(n, source))
          {
            let id = fn_id(file_path, &format!("{class_name}.{method_name}"));
            if known_fn_ids.contains(&id) {
              return Some(id);
            }
          }
        }
        let id = fn_id(file_path, &method_name);
        if known_fn_ids.contains(&id) {
          return Some(id);
        }
      }
      _ => {}
    }
  }
  None
}

fn fn_id(file_path: &str, name: &str) -> String {
  format!("fn:{file_path}#{name}")
}

fn string_literal_text(node: TsNode, source: &str) -> Option<String> {
  match node.kind() {
    "string" => {
      if node.named_child_count() > 0 {
        let mut parts = String::new();
        for i in 0..node.named_child_count() {
          let child = node.named_child(i).unwrap();
          if child.kind() == "string_fragment" || child.kind() == "escape_sequence" {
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
      for i in 0..node.named_child_count() {
        if node.named_child(i).unwrap().kind() == "template_substitution" {
          return None;
        }
      }
      let text = unquote(&node_text(node, source));
      if text.is_empty() {
        None
      } else {
        Some(text)
      }
    }
    _ => None,
  }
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
    path: Some(path.to_owned()),
    line,
  });
}

fn push_edge(
  edges: &mut Vec<Edge>,
  src: &str,
  dst: &str,
  kind: &str,
  confidence: f32,
  observed: Option<(&str, u32)>,
) {
  if edges
    .iter()
    .any(|e| e.src == src && e.dst == dst && e.kind == kind)
  {
    return;
  }
  let mut edge = Edge::new(src, dst, kind, confidence);
  if let Some((path, line)) = observed {
    edge = edge.observed(path, line);
  }
  edges.push(edge);
}

fn unquote(s: &str) -> String {
  let s = s.trim();
  if s.len() >= 2 {
    let bytes = s.as_bytes();
    let quote = bytes[0];
    if (quote == b'"' || quote == b'\'' || quote == b'`') && bytes[s.len() - 1] == quote {
      return s[1..s.len() - 1].to_owned();
    }
  }
  s.to_owned()
}

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;

  fn extract_with_seed(files: &[(&str, &str)], seed_fns: &[&str]) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-clickhouse-extract-{}-{}",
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
    let seed_nodes = seed_fns
      .iter()
      .map(|id| Node {
        id: (*id).to_owned(),
        kind: "fn".to_owned(),
        name: None,
        path: None,

        line: None,
      })
      .collect();
    let ctx = ExtractContext::with_seed(
      &tmp,
      files.iter().map(|(rel, _)| PathBuf::from(*rel)).collect(),
      seed_nodes,
      Vec::new(),
    );
    let result = ClickHouseExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn schema_and_client_reads_writes() {
    let result = extract_with_seed(
      &[
        (
          "clickhouse/001_events.sql",
          "CREATE TABLE analytics.events (\n  user_id UInt64,\n  event String,\n  ts DateTime\n)\nENGINE = MergeTree()\nORDER BY ts;\n\nCREATE MATERIALIZED VIEW analytics.events_daily_mv\nENGINE = SummingMergeTree()\nORDER BY day\nAS SELECT toDate(ts) AS day, count() AS cnt FROM analytics.events GROUP BY day;\n",
        ),
        (
          "src/queries.ts",
          "export async function insertEvent(client, row) {\n  await client.insert({ table: 'analytics.events', values: [row], format: 'JSONEachRow' });\n}\nexport async function listEvents(client) {\n  return client.query({ query: 'SELECT user_id FROM analytics.events', format: 'JSONEachRow' });\n}\n",
        ),
      ],
      &[
        "fn:src/queries.ts#insertEvent",
        "fn:src/queries.ts#listEvents",
      ],
    );
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "ch_table:analytics.events"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "ch_column:analytics.events.user_id"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "ch_mv:analytics.events_daily_mv"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "CONTAINS"
        && e.src == "ch_table:analytics.events"
        && e.dst == "ch_column:analytics.events.user_id"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "ch_mv:analytics.events_daily_mv"
        && e.dst == "ch_table:analytics.events"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "WRITES"
        && e.src == "fn:src/queries.ts#insertEvent"
        && e.dst == "ch_table:analytics.events"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:src/queries.ts#listEvents"
        && e.dst == "ch_table:analytics.events"
    }));
    assert!(!result
      .nodes
      .iter()
      .any(|n| n.id == "table:analytics.events"));
    assert!(!result.nodes.iter().any(|n| n.id == "table:public.events"));
  }

  #[test]
  fn skips_ident_and_interp() {
    let result = extract_with_seed(
      &[(
        "src/skip.ts",
        "export function bad(client, name, sql) {\n  client.insert({ table: name });\n  client.query({ query: sql });\n  client.query(`SELECT * FROM ${name}`);\n}\n",
      )],
      &["fn:src/skip.ts#bad"],
    );
    assert!(result.nodes.is_empty());
    assert!(result.edges.is_empty());
  }

  #[test]
  fn unique_const_member_insert() {
    let result = extract_with_seed(
      &[
        (
          "src/names.ts",
          "export const Tables = { Events: 'analytics.events' } as const;\n",
        ),
        (
          "src/write.ts",
          "export function write(client, row) { client.insert({ table: Tables.Events, values: [row] }); }\n",
        ),
      ],
      &["fn:src/write.ts#write"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "WRITES" && e.src == "fn:src/write.ts#write" && e.dst == "ch_table:analytics.events"
    }));
  }

  #[test]
  fn rust_clickhouse_client_query_reads_table() {
    let result = extract_with_seed(
      &[(
        "src/main.rs",
        r#"
use clickhouse::Client;
async fn list_events(client: Client) {
    client.query("SELECT user_id FROM analytics.events").fetch_all().await;
}
async fn migrate(client: Client) {
    client.query("CREATE TABLE analytics.extra (id UInt64) ENGINE = MergeTree ORDER BY id").execute().await;
}
"#,
      )],
      &["fn:demo::list_events", "fn:demo::migrate"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS" && e.src == "fn:demo::list_events" && e.dst == "ch_table:analytics.events"
    }));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "ch_table:analytics.extra"));
  }

  #[test]
  fn rust_postgres_query_is_not_clickhouse() {
    let result = extract_with_seed(
      &[(
        "src/lib.rs",
        r#"
async fn get_peer(pg: Client) {
    pg.query("SELECT id FROM public.peers WHERE name = $1", &[]).await;
}
"#,
      )],
      &["fn:demo::get_peer"],
    );
    assert!(!result.nodes.iter().any(|n| n.id.starts_with("ch_table:")));
    assert!(result.edges.is_empty());
  }
}
