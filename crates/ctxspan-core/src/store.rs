use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{params, Connection};

use std::collections::HashMap;

use crate::extractor::ExtractResult;
use crate::graph::{Edge, Node};

pub const SCHEMA_VERSION: i32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EdgeDirection {
  In,
  Out,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IncidentEdge {
  pub edge: Edge,
  pub neighbor: Node,
  pub direction: EdgeDirection,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GraphStats {
  pub nodes_by_kind: HashMap<String, usize>,
  pub edges_by_kind: HashMap<String, usize>,
  pub total_nodes: usize,
  pub total_edges: usize,
}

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

  pub fn get_edge(&self, src: &str, dst: &str, kind: &str) -> Result<Option<f32>> {
    let mut stmt = self.conn.prepare(
      "SELECT confidence FROM edges WHERE src = ?1 AND dst = ?2 AND kind = ?3",
    )?;
    let mut rows = stmt.query(params![src, dst, kind])?;
    if let Some(row) = rows.next()? {
      return Ok(Some(row.get(0)?));
    }
    Ok(None)
  }

  pub fn all_nodes(&self) -> Result<Vec<Node>> {
    let mut stmt = self.conn.prepare(
      "SELECT id, kind, name, path FROM nodes ORDER BY id",
    )?;
    let mut rows = stmt.query([])?;
    let mut nodes = Vec::new();
    while let Some(row) = rows.next()? {
      nodes.push(row_to_node(row)?);
    }
    Ok(nodes)
  }

  pub fn all_edges(&self) -> Result<Vec<Edge>> {
    let mut stmt = self.conn.prepare(
      "SELECT src, dst, kind, confidence FROM edges ORDER BY src, dst, kind",
    )?;
    let mut rows = stmt.query([])?;
    let mut edges = Vec::new();
    while let Some(row) = rows.next()? {
      edges.push(row_to_edge(row)?);
    }
    Ok(edges)
  }

  pub fn get_node(&self, id: &str) -> Result<Option<Node>> {
    let mut stmt = self.conn.prepare(
      "SELECT id, kind, name, path FROM nodes WHERE id = ?1",
    )?;
    let mut rows = stmt.query([id])?;
    if let Some(row) = rows.next()? {
      return Ok(Some(row_to_node(row)?));
    }
    Ok(None)
  }

  /// Find nodes by exact id, name, or last qualifier segment. Returns up to `limit` rows.
  pub fn find_nodes(&self, name: &str, limit: usize) -> Result<Vec<Node>> {
    let pattern = format!("%::{name}");
    let mut stmt = self.conn.prepare(
      "SELECT id, kind, name, path FROM nodes
       WHERE id = ?1 OR name = ?1 OR id LIKE ?2
       ORDER BY id
       LIMIT ?3",
    )?;
    let mut rows = stmt.query(params![name, pattern, limit as i64])?;
    let mut nodes = Vec::new();
    while let Some(row) = rows.next()? {
      nodes.push(row_to_node(row)?);
    }
    Ok(nodes)
  }

  pub fn count_matching_nodes(&self, name: &str) -> Result<usize> {
    let pattern = format!("%::{name}");
    let count: i64 = self.conn.query_row(
      "SELECT COUNT(*) FROM nodes WHERE id = ?1 OR name = ?1 OR id LIKE ?2",
      params![name, pattern],
      |row| row.get(0),
    )?;
    Ok(count as usize)
  }

  pub fn edges_in(&self, dst: &str, kind: &str) -> Result<Vec<(Edge, Node)>> {
    let mut stmt = self.conn.prepare(
      "SELECT e.src, e.dst, e.kind, e.confidence, n.id, n.kind, n.name, n.path
       FROM edges e
       JOIN nodes n ON n.id = e.src
       WHERE e.dst = ?1 AND e.kind = ?2
       ORDER BY e.src",
    )?;
    let mut rows = stmt.query(params![dst, kind])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
      out.push((row_to_edge(row)?, row_to_neighbor_node(row, 4)?));
    }
    Ok(out)
  }

  pub fn edges_out(&self, src: &str, kind: &str) -> Result<Vec<(Edge, Node)>> {
    let mut stmt = self.conn.prepare(
      "SELECT e.src, e.dst, e.kind, e.confidence, n.id, n.kind, n.name, n.path
       FROM edges e
       JOIN nodes n ON n.id = e.dst
       WHERE e.src = ?1 AND e.kind = ?2
       ORDER BY e.dst",
    )?;
    let mut rows = stmt.query(params![src, kind])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
      out.push((row_to_edge(row)?, row_to_neighbor_node(row, 4)?));
    }
    Ok(out)
  }

  pub fn incident_edges(
    &self,
    id: &str,
    exclude_kinds: &[&str],
  ) -> Result<Vec<IncidentEdge>> {
    let mut out = Vec::new();

    let mut stmt_in = self.conn.prepare(
      "SELECT e.src, e.dst, e.kind, e.confidence, n.id, n.kind, n.name, n.path
       FROM edges e
       JOIN nodes n ON n.id = e.src
       WHERE e.dst = ?1
       ORDER BY e.kind, e.src",
    )?;
    let mut rows_in = stmt_in.query([id])?;
    while let Some(row) = rows_in.next()? {
      let edge = row_to_edge(&row)?;
      if exclude_kinds.contains(&edge.kind.as_str()) {
        continue;
      }
      out.push(IncidentEdge {
        edge,
        neighbor: row_to_neighbor_node(&row, 4)?,
        direction: EdgeDirection::In,
      });
    }

    let mut stmt_out = self.conn.prepare(
      "SELECT e.src, e.dst, e.kind, e.confidence, n.id, n.kind, n.name, n.path
       FROM edges e
       JOIN nodes n ON n.id = e.dst
       WHERE e.src = ?1
       ORDER BY e.kind, e.dst",
    )?;
    let mut rows_out = stmt_out.query([id])?;
    while let Some(row) = rows_out.next()? {
      let edge = row_to_edge(&row)?;
      if exclude_kinds.contains(&edge.kind.as_str()) {
        continue;
      }
      out.push(IncidentEdge {
        edge,
        neighbor: row_to_neighbor_node(&row, 4)?,
        direction: EdgeDirection::Out,
      });
    }

    Ok(out)
  }

  pub fn stats(&self) -> Result<GraphStats> {
    let mut nodes_by_kind = HashMap::new();
    let mut stmt = self.conn.prepare("SELECT kind, COUNT(*) FROM nodes GROUP BY kind")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
      let kind: String = row.get(0)?;
      let count: i64 = row.get(1)?;
      nodes_by_kind.insert(kind, count as usize);
    }

    let mut edges_by_kind = HashMap::new();
    let mut stmt = self.conn.prepare("SELECT kind, COUNT(*) FROM edges GROUP BY kind")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
      let kind: String = row.get(0)?;
      let count: i64 = row.get(1)?;
      edges_by_kind.insert(kind, count as usize);
    }

    Ok(GraphStats {
      total_nodes: self.node_count()?,
      total_edges: self.edge_count()?,
      nodes_by_kind,
      edges_by_kind,
    })
  }
}

fn row_to_node(row: &rusqlite::Row<'_>) -> Result<Node> {
  Ok(Node {
    id: row.get(0)?,
    kind: row.get(1)?,
    name: row.get(2)?,
    path: row.get(3)?,
  })
}

fn row_to_edge(row: &rusqlite::Row<'_>) -> Result<Edge> {
  Ok(Edge {
    src: row.get(0)?,
    dst: row.get(1)?,
    kind: row.get(2)?,
    confidence: row.get(3)?,
  })
}

fn row_to_neighbor_node(row: &rusqlite::Row<'_>, offset: usize) -> Result<Node> {
  Ok(Node {
    id: row.get(offset)?,
    kind: row.get(offset + 1)?,
    name: row.get(offset + 2)?,
    path: row.get(offset + 3)?,
  })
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
