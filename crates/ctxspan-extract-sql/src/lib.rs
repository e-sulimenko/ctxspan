mod ids;
mod parse;
mod pg_queries;
mod rust_parse;
mod sql_query;
mod ts_parse;

use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{Edge, ExtractContext, ExtractResult, Extractor, Node};

use crate::ids::{column_id, migration_id, table_id};
use crate::parse::parse_sql_file;

pub const CONFIDENCE: f32 = 0.95;

pub use pg_queries::PgQueriesExtractor;

#[derive(Debug, Default, Clone, Copy)]
pub struct SqlMigrationsExtractor;

impl Extractor for SqlMigrationsExtractor {
  fn name(&self) -> &str {
    "sql-migrations"
  }

  fn files_of_interest(&self, files: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    files
      .iter()
      .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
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

    let mut nodes = Vec::new();
    let mut edges = Vec::new();

    for relative in &ctx.files {
      if relative.extension().is_none_or(|ext| ext != "sql") {
        continue;
      }

      let absolute = repo_root.join(relative);
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let migration_node_id = migration_id(&file_path);

      push_node(
        &mut nodes,
        Node {
          id: migration_node_id.clone(),
          kind: "migration".to_owned(),
          name: relative
            .file_name()
            .map(|n| n.to_string_lossy().into_owned()),
          path: Some(file_path.clone()),

          line: None,
        },
      );

      let parsed = parse_sql_file(&source);
      for ((schema, table_name), columns) in parsed.tables {
        let table_node_id = table_id(&schema, &table_name);
        push_node(
          &mut nodes,
          Node {
            id: table_node_id.clone(),
            kind: "table".to_owned(),
            name: Some(table_name.clone()),
            path: Some(file_path.clone()),

            line: None,
          },
        );
        push_edge(
          &mut edges,
          Edge::new(
            migration_node_id.clone(),
            table_node_id.clone(),
            "DEFINES",
            CONFIDENCE,
          ),
        );

        for column_name in columns {
          let column_node_id = column_id(&schema, &table_name, &column_name);
          push_node(
            &mut nodes,
            Node {
              id: column_node_id.clone(),
              kind: "column".to_owned(),
              name: Some(column_name.clone()),
              path: Some(file_path.clone()),

              line: None,
            },
          );
          push_edge(
            &mut edges,
            Edge::new(
              table_node_id.clone(),
              column_node_id,
              "CONTAINS",
              CONFIDENCE,
            ),
          );
        }
      }
    }

    Ok(ExtractResult { nodes, edges })
  }
}

fn push_node(nodes: &mut Vec<Node>, node: Node) {
  if !nodes.iter().any(|n| n.id == node.id) {
    nodes.push(node);
  }
}

fn push_edge(edges: &mut Vec<Edge>, edge: Edge) {
  if !edges
    .iter()
    .any(|e| e.src == edge.src && e.dst == edge.dst && e.kind == edge.kind)
  {
    edges.push(edge);
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;

  fn extract_sql(content: &str, rel_path: &str) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-sql-extract-{}-{}",
      std::process::id(),
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let path = PathBuf::from(rel_path);
    let absolute = tmp.join(&path);
    if let Some(parent) = absolute.parent() {
      std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&absolute, content).unwrap();

    let ctx = ExtractContext::new(&tmp, vec![path]);
    let result = SqlMigrationsExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn extract_single_migration() {
    let result = extract_sql(
      "CREATE TABLE public.users (user_id UUID, email TEXT);",
      "migrations/001_users.sql",
    );
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "migration:migrations/001_users.sql"));
    assert!(result.nodes.iter().any(|n| n.id == "table:public.users"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "column:public.users.user_id"));
    assert!(result.edges.iter().any(|e| e.kind == "DEFINES"));
    assert!(result.edges.iter().any(|e| e.kind == "CONTAINS"));
  }
}
