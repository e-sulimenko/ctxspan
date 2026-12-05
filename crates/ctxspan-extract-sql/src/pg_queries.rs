use std::collections::HashSet;
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::rust_parse::{is_rust_file, parse_rust_source};
use crate::sql_query::{parse_sql_query, READS};
use crate::ts_parse::{is_ts_file, parse_source};

pub const CONFIDENCE_READS: f32 = 0.80;
pub const CONFIDENCE_WRITES: f32 = 0.85;

#[derive(Debug, Default, Clone, Copy)]
pub struct PgQueriesExtractor;

impl Extractor for PgQueriesExtractor {
  fn name(&self) -> &str {
    "pg-queries"
  }

  fn files_of_interest(&self, files: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    files
      .iter()
      .filter(|path| is_ts_file(path) || is_rust_file(path))
      .cloned()
      .collect()
  }

  fn per_file_independent(&self) -> bool {
    true
  }

  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
    let repo_root = ctx
      .repo_root
      .canonicalize()
      .unwrap_or_else(|_| ctx.repo_root.clone());

    let known_ids: HashSet<String> = ctx.seed_nodes.iter().map(|n| n.id.clone()).collect();

    let seed_fns: Vec<Node> = ctx
      .seed_nodes
      .iter()
      .filter(|n| n.kind == "fn")
      .cloned()
      .collect();
    let known_fn_ids: HashSet<String> = seed_fns.iter().map(|n| n.id.clone()).collect();

    let mut edges = Vec::new();

    for relative in &ctx.files {
      let absolute = repo_root.join(relative);
      let file_path = relative.to_string_lossy().replace('\\', "/");

      if is_ts_file(relative) {
        let source =
          fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
        let tree = parse_source(&source, &file_path)?;
        collect_query_edges(
          tree.root_node(),
          &source,
          &file_path,
          &known_fn_ids,
          &known_ids,
          &mut edges,
        );
        continue;
      }

      if is_rust_file(relative) {
        let source =
          fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
        let tree = parse_rust_source(&source)?;
        collect_rust_query_edges(
          tree.root_node(),
          &source,
          &file_path,
          &seed_fns,
          &known_ids,
          &mut edges,
        );
      }
    }

    Ok(ExtractResult {
      nodes: Vec::new(),
      edges,
    })
  }
}

fn collect_query_edges(
  node: TsNode,
  source: &str,
  file_path: &str,
  known_fn_ids: &HashSet<String>,
  known_targets: &HashSet<String>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some((sql, line)) = extract_query_sql(node, source) {
      if let Some(caller_id) = enclosing_fn_id(node, source, file_path, known_fn_ids) {
        for access in parse_sql_query(&sql) {
          if known_targets.contains(&access.target_id) {
            push_edge(
              edges,
              &caller_id,
              &access.target_id,
              access.kind,
              if access.kind == READS {
                CONFIDENCE_READS
              } else {
                CONFIDENCE_WRITES
              },
              file_path,
              line,
            );
          }
        }
      }
    }
  }

  for i in 0..node.named_child_count() {
    collect_query_edges(
      node.named_child(i).unwrap(),
      source,
      file_path,
      known_fn_ids,
      known_targets,
      edges,
    );
  }
}

fn collect_rust_query_edges(
  node: TsNode,
  source: &str,
  file_path: &str,
  seed_fns: &[Node],
  known_targets: &HashSet<String>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some((sql, line)) = extract_rust_query_sql(node, source) {
      if let Some(caller_id) = enclosing_rust_fn_id(node, source, file_path, seed_fns) {
        for access in parse_sql_query(&sql) {
          if known_targets.contains(&access.target_id) {
            push_edge(
              edges,
              &caller_id,
              &access.target_id,
              access.kind,
              if access.kind == READS {
                CONFIDENCE_READS
              } else {
                CONFIDENCE_WRITES
              },
              file_path,
              line,
            );
          }
        }
      }
    }
  }

  for i in 0..node.named_child_count() {
    collect_rust_query_edges(
      node.named_child(i).unwrap(),
      source,
      file_path,
      seed_fns,
      known_targets,
      edges,
    );
  }
}

fn extract_rust_query_sql(node: TsNode, source: &str) -> Option<(String, u32)> {
  let function = node.child_by_field_name("function")?;
  if !is_rust_query_callee(function, source) {
    return None;
  }

  let args = node.child_by_field_name("arguments")?;
  for i in 0..args.named_child_count() {
    let arg = args.named_child(i).unwrap();
    if let Some(text) = rust_string_literal_text(arg, source) {
      return Some((text, line_number(arg.start_position().row)));
    }
  }
  None
}

const RUST_SQL_METHODS: &[&str] = &[
  "query",
  "query_one",
  "query_opt",
  "query_raw",
  "execute",
  "execute_raw",
  "prepare",
  "prepare_typed",
  "batch_execute",
];

fn is_rust_query_callee(node: TsNode, source: &str) -> bool {
  let name = match node.kind() {
    "identifier" => node_text(node, source),
    "field_expression" => node
      .child_by_field_name("field")
      .map(|n| node_text(n, source))
      .unwrap_or_default(),
    _ => return false,
  };
  RUST_SQL_METHODS.contains(&name.as_str())
}

fn rust_string_literal_text(node: TsNode, source: &str) -> Option<String> {
  match node.kind() {
    "string_literal" => Some(unquote(&node_text(node, source))),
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

fn extract_query_sql(node: TsNode, source: &str) -> Option<(String, u32)> {
  let function = node.child_by_field_name("function")?;
  if !is_query_callee(function, source) {
    return None;
  }

  let args = node.child_by_field_name("arguments")?;
  for i in 0..args.named_child_count() {
    let arg = args.named_child(i).unwrap();
    if let Some(text) = string_like_text(arg, source) {
      return Some((text, line_number(arg.start_position().row)));
    }
  }
  None
}

fn is_query_callee(node: TsNode, source: &str) -> bool {
  match node.kind() {
    "identifier" => node_text(node, source) == "query",
    "member_expression" => node
      .child_by_field_name("property")
      .map(|n| node_text(n, source) == "query")
      .unwrap_or(false),
    _ => false,
  }
}

fn string_like_text(node: TsNode, source: &str) -> Option<String> {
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

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;

  fn extract_with_seed(files: &[(&str, &str)], seed: &[Node]) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-pg-extract-{}-{}",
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
    let result = PgQueriesExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn pool_query_writes_column_when_in_seed() {
    let seed = vec![
      Node {
        id: "fn:src/db/users.ts#createUser".to_owned(),
        kind: "fn".to_owned(),
        name: None,
        path: None,

        line: None,
      },
      Node {
        id: "column:public.users.user_id".to_owned(),
        kind: "column".to_owned(),
        name: None,
        path: None,

        line: None,
      },
    ];
    let result = extract_with_seed(
      &[(
        "src/db/users.ts",
        "export async function createUser(pool) { await pool.query('INSERT INTO users (user_id) VALUES ($1)'); }",
      )],
      &seed,
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "WRITES"
        && e.src == "fn:src/db/users.ts#createUser"
        && e.dst == "column:public.users.user_id"
    }));
  }

  #[test]
  fn skips_edges_for_unknown_targets() {
    let seed = vec![Node {
      id: "fn:src/db/users.ts#createUser".to_owned(),
      kind: "fn".to_owned(),
      name: None,
      path: None,

      line: None,
    }];
    let result = extract_with_seed(
      &[(
        "src/db/users.ts",
        "export async function createUser(pool) { await pool.query('INSERT INTO users (user_id) VALUES ($1)'); }",
      )],
      &seed,
    );
    assert!(result.edges.is_empty());
  }

  /// Two query sites in one file. The string literal is a READS edge. The template with only
  /// an interpolation is not. On this pair the graph keeps 1 of 2.
  #[test]
  fn literal_query_is_kept_and_interpolated_query_is_absent() {
    let seed = vec![
      Node {
        id: "fn:src/db/users.ts#staticRead".to_owned(),
        kind: "fn".to_owned(),
        name: None,
        path: None,
        line: None,
      },
      Node {
        id: "fn:src/db/users.ts#dynamicRead".to_owned(),
        kind: "fn".to_owned(),
        name: None,
        path: None,
        line: None,
      },
      Node {
        id: "column:public.users.id".to_owned(),
        kind: "column".to_owned(),
        name: None,
        path: None,
        line: None,
      },
    ];
    let result = extract_with_seed(
      &[(
        "src/db/users.ts",
        r#"
export async function staticRead(pool) {
  await pool.query('SELECT id FROM users WHERE id = $1');
}
export async function dynamicRead(pool, sql) {
  await pool.query(`${sql}`);
}
"#,
      )],
      &seed,
    );
    let reads: Vec<_> = result
      .edges
      .iter()
      .filter(|e| e.kind == "READS" && e.dst == "column:public.users.id")
      .map(|e| e.src.as_str())
      .collect();
    assert_eq!(reads, vec!["fn:src/db/users.ts#staticRead"]);
    assert!(!result
      .edges
      .iter()
      .any(|e| e.src == "fn:src/db/users.ts#dynamicRead"));
  }

  #[test]
  fn rust_query_writes_column_when_in_seed() {
    let seed = vec![
      Node {
        id: "fn:data_slice::create_user".to_owned(),
        kind: "fn".to_owned(),
        name: Some("create_user".to_owned()),
        path: Some("src/main.rs".to_owned()),

        line: None,
      },
      Node {
        id: "column:public.users.user_id".to_owned(),
        kind: "column".to_owned(),
        name: None,
        path: None,

        line: None,
      },
    ];
    let result = extract_with_seed(
      &[(
        "src/main.rs",
        r#"async fn create_user() { query("INSERT INTO users (user_id) VALUES ($1)"); }
fn query(_: &str) {}"#,
      )],
      &seed,
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "WRITES"
        && e.src == "fn:data_slice::create_user"
        && e.dst == "column:public.users.user_id"
    }));
  }

  #[test]
  fn rust_prepare_typed_impl_method_reads_column() {
    let seed = vec![
      Node {
        id: "fn:catalog::Catalog.get_peer_id_i32".to_owned(),
        kind: "fn".to_owned(),
        name: Some("Catalog.get_peer_id_i32".to_owned()),
        path: Some("src/lib.rs".to_owned()),

        line: None,
      },
      Node {
        id: "column:public.peers.id".to_owned(),
        kind: "column".to_owned(),
        name: None,
        path: None,

        line: None,
      },
      Node {
        id: "table:public.peers".to_owned(),
        kind: "table".to_owned(),
        name: None,
        path: None,

        line: None,
      },
    ];
    let result = extract_with_seed(
      &[(
        "src/lib.rs",
        r#"
struct Catalog { pg: Client }
impl Catalog {
    pub async fn get_peer_id_i32(&self, peer_name: &str) {
        let stmt = self.pg.prepare_typed(
            "SELECT id FROM public.peers WHERE name = $1",
            &[],
        );
    }
}
"#,
      )],
      &seed,
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:catalog::Catalog.get_peer_id_i32"
        && e.dst == "column:public.peers.id"
    }));
  }
}
