mod ids;
mod ts_parse;

use std::collections::HashSet;
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::ids::collection_id;
use crate::ts_parse::{is_ts_file, parse_source};

pub const CONFIDENCE_READS: f32 = 0.80;
pub const CONFIDENCE_WRITES: f32 = 0.85;

const READ_METHODS: &[&str] = &["find", "findOne", "aggregate"];
const WRITE_METHODS: &[&str] = &[
  "insertOne",
  "insertMany",
  "updateOne",
  "deleteOne",
  "replaceOne",
];

#[derive(Debug, Default, Clone, Copy)]
pub struct MongoQueriesExtractor;

impl Extractor for MongoQueriesExtractor {
  fn name(&self) -> &str {
    "mongodb-queries"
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

    let mut nodes = Vec::new();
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

      collect_mongo_edges(
        tree.root_node(),
        &source,
        &file_path,
        &known_fn_ids,
        &mut nodes,
        &mut edges,
      );
    }

    Ok(ExtractResult { nodes, edges })
  }
}

fn collect_mongo_edges(
  node: TsNode,
  source: &str,
  file_path: &str,
  known_fn_ids: &HashSet<String>,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some((collection, edge_kind)) = mongo_access(node, source) {
      if let Some(caller_id) = enclosing_fn_id(node, source, file_path, known_fn_ids) {
        let collection_node_id = collection_id(&collection);
        push_collection_node(nodes, &collection, &file_path);
        push_edge(edges, &caller_id, &collection_node_id, edge_kind);
      }
    }
  }

  for i in 0..node.named_child_count() {
    collect_mongo_edges(
      node.named_child(i).unwrap(),
      source,
      file_path,
      known_fn_ids,
      nodes,
      edges,
    );
  }
}

fn mongo_access(node: TsNode, source: &str) -> Option<(String, &'static str)> {
  let function = node.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let method = function
    .child_by_field_name("property")
    .map(|n| node_text(n, source))?;

  let edge_kind = if READ_METHODS.contains(&method.as_str()) {
    "READS"
  } else if WRITE_METHODS.contains(&method.as_str()) {
    "WRITES"
  } else if method == "collection" {
    return collection_from_collection_call(node, source).map(|name| (name, "READS"));
  } else {
    return None;
  };

  let object = function.child_by_field_name("object")?;
  let collection = collection_name_from_expr(object, source)?;
  Some((collection, edge_kind))
}

fn collection_from_collection_call(node: TsNode, source: &str) -> Option<String> {
  let function = node.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let method = function
    .child_by_field_name("property")
    .map(|n| node_text(n, source))?;
  if method != "collection" {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  string_literal_arg(args, source)
}

fn collection_name_from_expr(node: TsNode, source: &str) -> Option<String> {
  if node.kind() == "call_expression" {
    return collection_from_collection_call(node, source);
  }
  if node.kind() == "member_expression" {
    let object = node.child_by_field_name("object")?;
    return collection_name_from_expr(object, source);
  }
  None
}

fn string_literal_arg(args: TsNode, source: &str) -> Option<String> {
  for i in 0..args.named_child_count() {
    let arg = args.named_child(i).unwrap();
    if let Some(text) = string_like_text(arg, source) {
      return Some(text);
    }
  }
  None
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
    if node.kind() == "function_declaration" || node.kind() == "generator_function_declaration" {
      let name = node
        .child_by_field_name("name")
        .map(|n| node_text(n, source))?;
      let id = format!("fn:{file_path}#{name}");
      if known_fn_ids.contains(&id) {
        return Some(id);
      }
    }
  }
  None
}

fn push_collection_node(nodes: &mut Vec<Node>, name: &str, path: &str) {
  let id = collection_id(name);
  if nodes.iter().any(|n| n.id == id) {
    return;
  }
  nodes.push(Node {
    id,
    kind: "collection".to_owned(),
    name: Some(name.to_owned()),
    path: Some(path.to_owned()),
  });
}

fn push_edge(edges: &mut Vec<Edge>, src: &str, dst: &str, kind: &str) {
  let confidence = if kind == "READS" {
    CONFIDENCE_READS
  } else {
    CONFIDENCE_WRITES
  };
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
  use std::path::PathBuf;

  fn extract_with_seed(files: &[(&str, &str)], seed_fns: &[&str]) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-mongo-extract-{}-{}",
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
      })
      .collect();

    let ctx = ExtractContext::with_seed(
      &tmp,
      files.iter().map(|(rel, _)| PathBuf::from(*rel)).collect(),
      seed_nodes,
      Vec::new(),
    );
    let result = MongoQueriesExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn collection_find_one_reads() {
    let result = extract_with_seed(
      &[(
        "src/mongo.ts",
        "export function findUser(db) { return db.collection('users').findOne({}); }",
      )],
      &["fn:src/mongo.ts#findUser"],
    );
    assert!(result.nodes.iter().any(|n| n.id == "collection:users"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS" && e.src == "fn:src/mongo.ts#findUser" && e.dst == "collection:users"
    }));
  }

  #[test]
  fn insert_one_writes() {
    let result = extract_with_seed(
      &[(
        "src/mongo.ts",
        "export function saveUser(db) { return db.collection('users').insertOne({}); }",
      )],
      &["fn:src/mongo.ts#saveUser"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "WRITES" && e.src == "fn:src/mongo.ts#saveUser" && e.dst == "collection:users"
    }));
  }
}
