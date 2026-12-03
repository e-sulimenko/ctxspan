mod ids;
mod parse;
mod schema;

use std::collections::{HashMap, HashSet};
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::ids::{column_id, table_id};
use crate::parse::{is_prisma_file, is_ts_file, parse_source};
use crate::schema::{parse_schema, PrismaModel};

pub const CONFIDENCE_READS: f32 = 0.80;
pub const CONFIDENCE_WRITES: f32 = 0.85;
pub const CONFIDENCE_SCHEMA: f32 = 0.95;

const READ_METHODS: &[&str] = &[
  "findMany",
  "findUnique",
  "findFirst",
  "findUniqueOrThrow",
  "findFirstOrThrow",
  "count",
  "aggregate",
  "groupBy",
];
const WRITE_METHODS: &[&str] = &[
  "create",
  "createMany",
  "createManyAndReturn",
  "update",
  "updateMany",
  "updateManyAndReturn",
  "upsert",
  "delete",
  "deleteMany",
];

#[derive(Debug, Default, Clone, Copy)]
pub struct PrismaExtractor;

impl Extractor for PrismaExtractor {
  fn name(&self) -> &str {
    "prisma"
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

    let mut models = Vec::new();
    let mut nodes = Vec::new();
    let mut edges = Vec::new();

    for relative in &ctx.files {
      if !is_prisma_file(relative) {
        continue;
      }
      let absolute = repo_root.join(relative);
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      for model in parse_schema(&source) {
        emit_model(&model, &file_path, &mut nodes, &mut edges);
        models.push(model);
      }
    }

    let mut delegate_to_table: HashMap<String, String> = HashMap::new();
    for model in &models {
      let id = table_id(&model.schema, &model.table);
      match delegate_to_table.get(&model.client) {
        None => {
          delegate_to_table.insert(model.client.clone(), id);
        }
        Some(old) if old == &id => {}
        Some(_) => {
          delegate_to_table.insert(model.client.clone(), String::new());
        }
      }
    }
    delegate_to_table.retain(|_, v| !v.is_empty());

    for relative in &ctx.files {
      if !is_ts_file(relative) {
        continue;
      }
      let absolute = repo_root.join(relative);
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let tree = parse_source(&source, &file_path)?;
      collect_accesses(
        tree.root_node(),
        &source,
        &file_path,
        &delegate_to_table,
        &known_fn_ids,
        &mut edges,
      );
    }

    Ok(ExtractResult { nodes, edges })
  }
}

fn emit_model(model: &PrismaModel, file_path: &str, nodes: &mut Vec<Node>, edges: &mut Vec<Edge>) {
  let tid = table_id(&model.schema, &model.table);
  push_node(
    nodes,
    Node {
      id: tid.clone(),
      kind: "table".to_owned(),
      name: Some(model.table.clone()),
      path: Some(file_path.to_owned()),

      line: None,
    },
  );
  for col in &model.columns {
    let cid = column_id(&model.schema, &model.table, col);
    push_node(
      nodes,
      Node {
        id: cid.clone(),
        kind: "column".to_owned(),
        name: Some(col.clone()),
        path: Some(file_path.to_owned()),

        line: None,
      },
    );
    push_edge(edges, &tid, &cid, "CONTAINS", CONFIDENCE_SCHEMA, None);
  }
}

fn collect_accesses(
  node: TsNode,
  source: &str,
  file_path: &str,
  delegate_to_table: &HashMap<String, String>,
  known_fn_ids: &HashSet<String>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some((table, edge_kind)) = prisma_access(node, source, delegate_to_table) {
      if let Some(caller_id) = enclosing_fn_id(node, source, file_path, known_fn_ids) {
        let confidence = if edge_kind == "READS" {
          CONFIDENCE_READS
        } else {
          CONFIDENCE_WRITES
        };
        push_edge(
          edges,
          &caller_id,
          &table,
          edge_kind,
          confidence,
          Some((file_path, line_number(node.start_position().row))),
        );
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_accesses(
      node.named_child(i).unwrap(),
      source,
      file_path,
      delegate_to_table,
      known_fn_ids,
      edges,
    );
  }
}

fn prisma_access(
  node: TsNode,
  source: &str,
  delegate_to_table: &HashMap<String, String>,
) -> Option<(String, &'static str)> {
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
  } else {
    return None;
  };
  let object = function.child_by_field_name("object")?;
  if object.kind() != "member_expression" {
    return None;
  }
  let delegate = object
    .child_by_field_name("property")
    .map(|n| node_text(n, source))?;
  let table = delegate_to_table.get(&delegate)?.clone();
  Some((table, edge_kind))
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

fn push_node(nodes: &mut Vec<Node>, node: Node) {
  if nodes.iter().any(|n| n.id == node.id) {
    return;
  }
  nodes.push(node);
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

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;

  fn extract_with_seed(files: &[(&str, &str)], seed_fns: &[&str]) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-prisma-extract-{}-{}",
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
    let result = PrismaExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn schema_tables_and_contains() {
    let result = extract_with_seed(
      &[(
        "prisma/schema.prisma",
        "model User {\n  id Int @id\n  email String\n  @@map(\"users\")\n}\n",
      )],
      &[],
    );
    assert!(result.nodes.iter().any(|n| n.id == "table:public.users"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "column:public.users.email"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "CONTAINS" && e.src == "table:public.users" && e.dst == "column:public.users.email"
    }));
  }

  #[test]
  fn find_many_reads_and_create_writes() {
    let result = extract_with_seed(
      &[
        (
          "prisma/schema.prisma",
          "model User {\n  id Int @id\n  email String\n  @@map(\"users\")\n}\n",
        ),
        (
          "src/users.ts",
          "export async function listUsers(prisma) { return prisma.user.findMany(); }\nexport async function createUser(prisma) { return prisma.user.create({ data: { email: 'a@b.c' } }); }\n",
        ),
      ],
      &[
        "fn:src/users.ts#listUsers",
        "fn:src/users.ts#createUser",
      ],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:src/users.ts#listUsers"
        && e.dst == "table:public.users"
        && (e.confidence - CONFIDENCE_READS).abs() < f32::EPSILON
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "WRITES"
        && e.src == "fn:src/users.ts#createUser"
        && e.dst == "table:public.users"
        && (e.confidence - CONFIDENCE_WRITES).abs() < f32::EPSILON
    }));
  }

  #[test]
  fn this_prisma_delegate() {
    let result = extract_with_seed(
      &[
        (
          "prisma/schema.prisma",
          "model User {\n  id Int @id\n  @@map(\"users\")\n}\n",
        ),
        (
          "src/user.service.ts",
          "export class UserService {\n  async list() { return this.prisma.user.findMany(); }\n}",
        ),
      ],
      &["fn:src/user.service.ts#UserService.list"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:src/user.service.ts#UserService.list"
        && e.dst == "table:public.users"
    }));
  }

  #[test]
  fn skips_unknown_delegate() {
    let result = extract_with_seed(
      &[
        (
          "prisma/schema.prisma",
          "model User {\n  id Int @id\n  @@map(\"users\")\n}\n",
        ),
        (
          "src/users.ts",
          "export async function list(prisma) { return prisma.order.findMany(); }\n",
        ),
      ],
      &["fn:src/users.ts#list"],
    );
    assert!(!result.edges.iter().any(|e| e.kind == "READS"));
  }

  #[test]
  fn skips_relation_field() {
    let result = extract_with_seed(
      &[(
        "prisma/schema.prisma",
        "model User {\n  id Int @id\n  posts Post[]\n  @@map(\"users\")\n}\nmodel Post {\n  id Int @id\n  user User @relation(fields: [userId], references: [id])\n  userId Int\n  @@map(\"posts\")\n}\n",
      )],
      &[],
    );
    assert!(!result
      .nodes
      .iter()
      .any(|n| n.id == "column:public.users.posts"));
    assert!(!result
      .nodes
      .iter()
      .any(|n| n.id == "column:public.posts.user"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "column:public.posts.userId"));
  }
}
