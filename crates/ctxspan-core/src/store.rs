use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{params, Connection};

use crate::extractor::ExtractResult;

pub const SCHEMA_VERSION: i32 = 1;

pub struct GraphStore {
  conn: Connection,
}

impl GraphStore {
  pub fn open(path: &Path) -> Result<Self> {
    if let Some(parent) = path.parent() {
      fs::create_dir_all(parent)
        .with_context(|| format!("create directory {}", parent.display()))?;
    }
    let conn = Connection::open(path)
      .with_context(|| format!("open graph database {}", path.display()))?;
    let store = Self { conn };
    store.init_schema()?;
    Ok(store)
  }

  fn init_schema(&self) -> Result<()> {
    self.conn.execute_batch(
      "
      CREATE TABLE IF NOT EXISTS schema_version (
        version INTEGER NOT NULL
      );
      CREATE TABLE IF NOT EXISTS nodes (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL,
        name TEXT,
        path TEXT
      );
      CREATE TABLE IF NOT EXISTS edges (
        src TEXT NOT NULL,
        dst TEXT NOT NULL,
        kind TEXT NOT NULL,
        confidence REAL NOT NULL,
        source_extractor TEXT,
        PRIMARY KEY (src, dst, kind),
        FOREIGN KEY (src) REFERENCES nodes(id),
        FOREIGN KEY (dst) REFERENCES nodes(id)
      );
      CREATE INDEX IF NOT EXISTS idx_edges_src ON edges(src);
      CREATE INDEX IF NOT EXISTS idx_edges_dst ON edges(dst);
      ",
    )?;

    let version: Option<i32> = self
      .conn
      .query_row("SELECT version FROM schema_version LIMIT 1", [], |row| row.get(0))
      .ok();

    match version {
      None => {
        self
          .conn
          .execute("INSERT INTO schema_version (version) VALUES (?1)", [SCHEMA_VERSION])?;
      }
      Some(v) if v == SCHEMA_VERSION => {}
      Some(v) => {
        anyhow::bail!("unsupported graph schema version {v} (expected {SCHEMA_VERSION})");
      }
    }

    Ok(())
  }

  pub fn replace_all(&mut self, result: &ExtractResult, source_extractor: &str) -> Result<()> {
    let tx = self
      .conn
      .transaction()
      .context("begin graph replace transaction")?;

    tx.execute("DELETE FROM edges", [])?;
    tx.execute("DELETE FROM nodes", [])?;

    {
      let mut insert_node = tx.prepare(
        "INSERT INTO nodes (id, kind, name, path) VALUES (?1, ?2, ?3, ?4)",
      )?;
      for node in &result.nodes {
        insert_node.execute(params![
          node.id,
          node.kind,
          node.name,
          node.path,
        ])?;
      }
    }

    {
      let mut insert_edge = tx.prepare(
        "INSERT INTO edges (src, dst, kind, confidence, source_extractor)
         VALUES (?1, ?2, ?3, ?4, ?5)",
      )?;
      for edge in &result.edges {
        insert_edge.execute(params![
          edge.src,
          edge.dst,
          edge.kind,
          edge.confidence,
          source_extractor,
        ])?;
      }
    }

    tx.commit().context("commit graph replace transaction")?;
    Ok(())
  }

  pub fn node_count(&self) -> Result<usize> {
    let count: i64 = self
      .conn
      .query_row("SELECT COUNT(*) FROM nodes", [], |row| row.get(0))?;
    Ok(count as usize)
  }

  pub fn edge_count(&self) -> Result<usize> {
    let count: i64 = self
      .conn
      .query_row("SELECT COUNT(*) FROM edges", [], |row| row.get(0))?;
    Ok(count as usize)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::graph::{Edge, Node};
  use std::time::{SystemTime, UNIX_EPOCH};

  fn temp_db_path() -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
      "ctxspan-graph-{}-{}",
      std::process::id(),
      SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ))
  }

  #[test]
  fn roundtrip_replace_all() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);

    let result = ExtractResult {
      nodes: vec![
        Node {
          id: "fn:demo::a".to_owned(),
          kind: "fn".to_owned(),
          name: Some("a".to_owned()),
          path: Some("src/lib.rs".to_owned()),
        },
        Node {
          id: "fn:demo::b".to_owned(),
          kind: "fn".to_owned(),
          name: Some("b".to_owned()),
          path: Some("src/lib.rs".to_owned()),
        },
      ],
      edges: vec![Edge {
        src: "fn:demo::a".to_owned(),
        dst: "fn:demo::b".to_owned(),
        kind: "CALLS".to_owned(),
        confidence: 0.9,
      }],
    };

    let mut store = GraphStore::open(&path).unwrap();
    store.replace_all(&result, "rust-core").unwrap();
    assert_eq!(store.node_count().unwrap(), 2);
    assert_eq!(store.edge_count().unwrap(), 1);

    let mut store2 = GraphStore::open(&path).unwrap();
    store2.replace_all(&ExtractResult::default(), "rust-core").unwrap();
    assert_eq!(store2.node_count().unwrap(), 0);
    assert_eq!(store2.edge_count().unwrap(), 0);

    let _ = fs::remove_file(&path);
  }
}
