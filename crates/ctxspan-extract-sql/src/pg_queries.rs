use std::collections::HashSet;
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{Edge, ExtractContext, ExtractResult, Extractor};
use tree_sitter::Node as TsNode;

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

  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
    let repo_root = ctx
      .repo_root
      .canonicalize()
      .unwrap_or_else(|_| ctx.repo_root.clone());

    let known_ids: HashSet<String> = ctx.seed_nodes.iter().map(|n| n.id.clone()).collect();

    let known_fn_ids: HashSet<String> = ctx
      .seed_nodes
      .iter()
      .filter(|n| n.kind == "fn")
      .map(|n| n.id.clone())
      .collect();

    let mut edges = Vec::new();

    for relative in &ctx.files {
      if !is_ts_file(relative) {
        continue;
      }

      let absolute = repo_root.join(relative);
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let tree = parse_source(&source, &file_path)?;

      collect_query_edges(
        tree.root_node(),
        &source,
        &file_path,
        &known_fn_ids,
        &known_ids,
        &mut edges,
      );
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
    if let Some(sql) = extract_query_sql(node, source) {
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

fn extract_query_sql(node: TsNode, source: &str) -> Option<String> {
  let function = node.child_by_field_name("function")?;
  if !is_query_callee(function, source) {
    return None;
  }

  let args = node.child_by_field_name("arguments")?;
  for i in 0..args.named_child_count() {
    let arg = args.named_child(i).unwrap();
    if let Some(text) = string_like_text(arg, source) {
      return Some(text);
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

fn push_edge(edges: &mut Vec<Edge>, src: &str, dst: &str, kind: &str, confidence: f32) {
  if edges
    .iter()
    .any(|e| e.src == src && e.dst == dst && e.kind == kind)
  {
    return;
  }
  edges.push(Edge {
    src: src.to_owned(),
    dst: dst.to_owned(),
    kind: kind.to_owned(),
    confidence,
  });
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
  use ctxspan_core::Node;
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
      },
      Node {
        id: "column:public.users.user_id".to_owned(),
        kind: "column".to_owned(),
        name: None,
        path: None,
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
}
