use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use rusqlite::{params, Connection};

use crate::extractor::ExtractResult;
use crate::graph::{Edge, Node};
use crate::indexer::IndexTimings;

pub const SCHEMA_VERSION: i32 = 4;
const LAST_INDEX_AT_KEY: &str = "last_index_at";
const LAST_INDEX_TIMINGS_KEY: &str = "last_index";
const EXTRACTOR_FP_KEY: &str = "extractor_fingerprint";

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
  /// MAX(file_hashes.indexed_at) as unix seconds, or None if the table is empty.
  pub indexed_at: Option<i64>,
}

pub struct GraphStore {
  conn: Connection,
  /// `.ctxspan/graph.db` path; used to detect the repo kind (client vs server)
  /// without threading the config through every query.
  path: std::path::PathBuf,
}

impl GraphStore {
  pub fn open(path: &Path) -> Result<Self> {
    if let Some(parent) = path.parent() {
      fs::create_dir_all(parent)
        .with_context(|| format!("create directory {}", parent.display()))?;
    }
    let conn =
      Connection::open(path).with_context(|| format!("open graph database {}", path.display()))?;
    // Wait for a concurrent writer/index instead of failing with SQLITE_BUSY.
    conn
      .busy_timeout(Duration::from_secs(5))
      .context("set sqlite busy timeout")?;
    let store = Self {
      conn,
      path: path.to_path_buf(),
    };
    store.init_schema()?;
    Ok(store)
  }

  /// A GraphQL client app (Apollo/urql/codegen) has no server resolvers by
  /// definition, so unresolved `gql:` nodes are not coverage holes there.
  /// Server markers win when a repo is full-stack.
  pub fn is_client_graph(&self) -> bool {
    let Some(repo_root) = self.path.parent().and_then(|p| p.parent()) else {
      return false;
    };
    let Ok(package) = fs::read_to_string(repo_root.join("package.json")) else {
      return false;
    };
    let has_client = [
      "@apollo/client",
      "urql",
      "relay-runtime",
      "@graphql-codegen/",
      "graphql.macro",
    ]
    .iter()
    .any(|marker| package.contains(marker));
    let has_server = [
      "apollo-server",
      "graphql-yoga",
      "type-graphql",
      "@nestjs/graphql",
      "mercurius",
      "express-graphql",
      "graphql-http",
    ]
    .iter()
    .any(|marker| package.contains(marker));
    has_client && !has_server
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
        path TEXT,
        line INTEGER
      );
      CREATE TABLE IF NOT EXISTS edges (
        src TEXT NOT NULL,
        dst TEXT NOT NULL,
        kind TEXT NOT NULL,
        confidence REAL NOT NULL,
        source_extractor TEXT,
        source_path TEXT,
        source_line INTEGER,
        PRIMARY KEY (src, dst, kind),
        FOREIGN KEY (src) REFERENCES nodes(id),
        FOREIGN KEY (dst) REFERENCES nodes(id)
      );
      CREATE INDEX IF NOT EXISTS idx_edges_src ON edges(src);
      CREATE INDEX IF NOT EXISTS idx_edges_dst ON edges(dst);
      CREATE TABLE IF NOT EXISTS meta (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
      );
      ",
    )?;

    let version: Option<i32> = self
      .conn
      .query_row("SELECT version FROM schema_version LIMIT 1", [], |row| {
        row.get(0)
      })
      .ok();

    match version {
      None => {
        self.conn.execute_batch(
          "
          CREATE TABLE IF NOT EXISTS file_hashes (
            path TEXT PRIMARY KEY,
            content_hash TEXT NOT NULL,
            indexed_at INTEGER NOT NULL
          );
          CREATE INDEX IF NOT EXISTS idx_nodes_path ON nodes(path);
          ",
        )?;
        self.conn.execute(
          "INSERT INTO schema_version (version) VALUES (?1)",
          [SCHEMA_VERSION],
        )?;
      }
      Some(1) => {
        self.conn.execute_batch(
          "
          CREATE TABLE IF NOT EXISTS file_hashes (
            path TEXT PRIMARY KEY,
            content_hash TEXT NOT NULL,
            indexed_at INTEGER NOT NULL
          );
          CREATE INDEX IF NOT EXISTS idx_nodes_path ON nodes(path);
          ",
        )?;
        self.add_location_columns()?;
        self
          .conn
          .execute("UPDATE schema_version SET version = ?1", [SCHEMA_VERSION])?;
      }
      Some(2) => {
        self.add_location_columns()?;
        self
          .conn
          .execute("UPDATE schema_version SET version = ?1", [SCHEMA_VERSION])?;
      }
      Some(3) => {
        self
          .conn
          .execute("UPDATE schema_version SET version = ?1", [SCHEMA_VERSION])?;
      }
      Some(v) if v == SCHEMA_VERSION => {}
      Some(v) => {
        anyhow::bail!("unsupported graph schema version {v} (expected {SCHEMA_VERSION})");
      }
    }

    Ok(())
  }

  fn add_location_columns(&self) -> Result<()> {
    self.conn.execute_batch(
      "
      ALTER TABLE nodes ADD COLUMN line INTEGER;
      ALTER TABLE edges ADD COLUMN source_path TEXT;
      ALTER TABLE edges ADD COLUMN source_line INTEGER;
      ",
    )?;
    Ok(())
  }

  pub fn replace_all(&mut self, result: &ExtractResult, source_extractor: &str) -> Result<()> {
    let tx = self
      .conn
      .transaction()
      .context("begin graph replace transaction")?;

    tx.execute("DELETE FROM edges", [])?;
    tx.execute("DELETE FROM nodes", [])?;

    insert_nodes(&tx, &result.nodes)?;
    insert_edges(&tx, &result.edges, source_extractor)?;

    tx.commit().context("commit graph replace transaction")?;
    Ok(())
  }

  pub fn upsert_graph(&mut self, result: &ExtractResult, source_extractor: &str) -> Result<()> {
    let tx = self
      .conn
      .transaction()
      .context("begin graph upsert transaction")?;

    {
      let existing_test = test_path_condition("nodes");
      let new_test = test_path_condition("excluded");
      let replace_with_new = format!("{existing_test} AND NOT {new_test}");
      let mut stmt = tx.prepare(&format!(
        "INSERT INTO nodes (id, kind, name, path, line) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET
           kind = ?2,
           name = ?3,
           path = CASE
             WHEN nodes.path IS NULL THEN excluded.path
             WHEN excluded.path IS NULL THEN nodes.path
             WHEN {replace_with_new} THEN excluded.path
             ELSE nodes.path
           END,
           line = CASE
             WHEN nodes.path IS NULL THEN excluded.line
             WHEN {replace_with_new} THEN excluded.line
             ELSE COALESCE(nodes.line, excluded.line)
           END"
      ))?;
      for node in &result.nodes {
        stmt.execute(params![node.id, node.kind, node.name, node.path, node.line])?;
      }
    }

    {
      let mut stmt = tx.prepare(
        "INSERT INTO edges (src, dst, kind, confidence, source_extractor, source_path, source_line)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(src, dst, kind) DO UPDATE SET
           confidence = ?4,
           source_extractor = ?5,
           source_path = COALESCE(edges.source_path, excluded.source_path),
           source_line = COALESCE(edges.source_line, excluded.source_line)",
      )?;
      for edge in &result.edges {
        stmt.execute(params![
          edge.src,
          edge.dst,
          edge.kind,
          edge.confidence,
          source_extractor,
          edge.source_path,
          edge.source_line,
        ])?;
      }
    }

    tx.commit().context("commit graph upsert transaction")?;
    Ok(())
  }

  pub fn delete_by_paths(&mut self, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
      return Ok(());
    }

    let tx = self
      .conn
      .transaction()
      .context("begin delete_by_paths transaction")?;

    delete_paths_in(&tx, paths)?;

    tx.commit().context("commit delete_by_paths transaction")?;
    Ok(())
  }

  /// One transaction for the whole extract stage: optional full clear, deletes,
  /// then every extractor's nodes/edges in plan order.
  ///
  /// `prepare_cached` means two statements per run, not two per extractor, and
  /// a mid-write error rolls everything back, so the previous graph stays
  /// readable. Returns per-extractor insert time in milliseconds.
  pub fn write_batch(
    &mut self,
    outputs: &[(&str, &ExtractResult)],
    delete_paths: &[String],
    replace_all: bool,
  ) -> Result<Vec<u64>> {
    let tx = self
      .conn
      .transaction()
      .context("begin graph write transaction")?;

    if replace_all {
      tx.execute("DELETE FROM edges", [])?;
      tx.execute("DELETE FROM nodes", [])?;
    }
    if !delete_paths.is_empty() {
      delete_paths_in(&tx, delete_paths)?;
    }

    let replace_with_new = {
      let existing_test = test_path_condition("nodes");
      let new_test = test_path_condition("excluded");
      format!("{existing_test} AND NOT {new_test}")
    };
    let mut node_stmt = tx.prepare_cached(&format!(
      "INSERT INTO nodes (id, kind, name, path, line) VALUES (?1, ?2, ?3, ?4, ?5)
       ON CONFLICT(id) DO UPDATE SET
         kind = ?2,
         name = ?3,
         path = CASE
           WHEN nodes.path IS NULL THEN excluded.path
           WHEN excluded.path IS NULL THEN nodes.path
           WHEN {replace_with_new} THEN excluded.path
           ELSE nodes.path
         END,
         line = CASE
           WHEN nodes.path IS NULL THEN excluded.line
           WHEN {replace_with_new} THEN excluded.line
           ELSE COALESCE(nodes.line, excluded.line)
         END"
    ))?;
    let mut edge_stmt = tx.prepare_cached(
      "INSERT INTO edges (src, dst, kind, confidence, source_extractor, source_path, source_line)
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
       ON CONFLICT(src, dst, kind) DO UPDATE SET
         confidence = ?4,
         source_extractor = ?5,
         source_path = COALESCE(edges.source_path, excluded.source_path),
         source_line = COALESCE(edges.source_line, excluded.source_line)",
    )?;

    let mut per_extractor = Vec::with_capacity(outputs.len());
    for (source_extractor, result) in outputs {
      let start = std::time::Instant::now();
      for node in &result.nodes {
        node_stmt.execute(params![node.id, node.kind, node.name, node.path, node.line])?;
      }
      for edge in &result.edges {
        edge_stmt.execute(params![
          edge.src,
          edge.dst,
          edge.kind,
          edge.confidence,
          source_extractor,
          edge.source_path,
          edge.source_line,
        ])?;
      }
      per_extractor.push(start.elapsed().as_millis() as u64);
    }
    drop(node_stmt);
    drop(edge_stmt);

    tx.commit().context("commit graph write transaction")?;
    Ok(per_extractor)
  }

  pub fn all_file_hashes(&self) -> Result<HashMap<String, String>> {
    let mut stmt = self
      .conn
      .prepare("SELECT path, content_hash FROM file_hashes")?;
    let mut rows = stmt.query([])?;
    let mut out = HashMap::new();
    while let Some(row) = rows.next()? {
      let path: String = row.get(0)?;
      let hash: String = row.get(1)?;
      out.insert(path, hash);
    }
    Ok(out)
  }

  pub fn upsert_file_hashes(&mut self, entries: &[(String, String)]) -> Result<()> {
    if entries.is_empty() {
      return Ok(());
    }

    let indexed_at = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap_or_default()
      .as_secs() as i64;

    let tx = self
      .conn
      .transaction()
      .context("begin file_hashes upsert transaction")?;

    let mut stmt = tx.prepare(
      "INSERT INTO file_hashes (path, content_hash, indexed_at) VALUES (?1, ?2, ?3)
       ON CONFLICT(path) DO UPDATE SET content_hash = ?2, indexed_at = ?3",
    )?;
    for (path, hash) in entries {
      stmt.execute(params![path, hash, indexed_at])?;
    }
    stmt.finalize()?;

    tx.commit()
      .context("commit file_hashes upsert transaction")?;
    Ok(())
  }

  pub fn delete_file_hashes(&mut self, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
      return Ok(());
    }

    let tx = self
      .conn
      .transaction()
      .context("begin file_hashes delete transaction")?;

    for path in paths {
      tx.execute("DELETE FROM file_hashes WHERE path = ?1", [path])?;
    }

    tx.commit()
      .context("commit file_hashes delete transaction")?;
    Ok(())
  }

  pub fn replace_file_hashes(&mut self, entries: &[(String, String)]) -> Result<()> {
    let tx = self
      .conn
      .transaction()
      .context("begin file_hashes replace transaction")?;

    tx.execute("DELETE FROM file_hashes", [])?;

    if !entries.is_empty() {
      let indexed_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
      let mut stmt =
        tx.prepare("INSERT INTO file_hashes (path, content_hash, indexed_at) VALUES (?1, ?2, ?3)")?;
      for (path, hash) in entries {
        stmt.execute(params![path, hash, indexed_at])?;
      }
    }

    tx.commit()
      .context("commit file_hashes replace transaction")?;
    Ok(())
  }

  pub fn nodes_with_paths(&self, paths: &[String]) -> Result<Vec<Node>> {
    if paths.is_empty() {
      return Ok(Vec::new());
    }

    let mut nodes = Vec::new();
    for path in paths {
      let mut stmt = self
        .conn
        .prepare("SELECT id, kind, name, path, line FROM nodes WHERE path = ?1 ORDER BY id")?;
      let mut rows = stmt.query([path])?;
      while let Some(row) = rows.next()? {
        nodes.push(row_to_node(row)?);
      }
    }
    Ok(nodes)
  }

  pub fn edges_touching_nodes(&self, node_ids: &[String]) -> Result<Vec<Edge>> {
    if node_ids.is_empty() {
      return Ok(Vec::new());
    }

    let mut edges = Vec::new();
    let mut seen = HashSet::new();

    for id in node_ids {
      let mut stmt = self.conn.prepare(
        "SELECT src, dst, kind, confidence, source_extractor, source_path, source_line FROM edges
         WHERE src = ?1 OR dst = ?1
         ORDER BY src, dst, kind",
      )?;
      let mut rows = stmt.query([id])?;
      while let Some(row) = rows.next()? {
        let edge = row_to_edge(row)?;
        let key = (edge.src.clone(), edge.dst.clone(), edge.kind.clone());
        if seen.insert(key) {
          edges.push(edge);
        }
      }
    }

    Ok(edges)
  }

  /// Repo-relative paths of nodes with outgoing edges into nodes on `changed_paths`.
  /// Walks `edge_kinds` transitively (re-export / caller chains). Cycles are skipped;
  /// `changed_paths` themselves are not included. The visited set bounds the walk
  /// (at most the files already in the graph).
  pub fn dependent_paths(
    &self,
    changed_paths: &[String],
    edge_kinds: &[&str],
  ) -> Result<Vec<String>> {
    if changed_paths.is_empty() || edge_kinds.is_empty() {
      return Ok(Vec::new());
    }

    let mut visited: HashSet<String> = changed_paths.iter().cloned().collect();
    let mut dependents = HashSet::new();
    let mut frontier: VecDeque<String> = changed_paths.iter().cloned().collect();

    while let Some(changed_path) = frontier.pop_front() {
      for path in self.direct_dependent_paths(&changed_path, edge_kinds)? {
        if visited.insert(path.clone()) {
          dependents.insert(path.clone());
          frontier.push_back(path);
        }
      }
    }

    let mut out: Vec<String> = dependents.into_iter().collect();
    out.sort();
    Ok(out)
  }

  fn direct_dependent_paths(&self, changed_path: &str, edge_kinds: &[&str]) -> Result<Vec<String>> {
    let mut dependents = Vec::new();
    for kind in edge_kinds {
      let mut stmt = self.conn.prepare(
        "SELECT DISTINCT src.path
         FROM edges e
         JOIN nodes dst ON dst.id = e.dst
         JOIN nodes src ON src.id = e.src
         WHERE dst.path = ?1 AND e.kind = ?2 AND src.path IS NOT NULL",
      )?;
      let mut rows = stmt.query(params![changed_path, kind])?;
      while let Some(row) = rows.next()? {
        dependents.push(row.get(0)?);
      }
    }
    Ok(dependents)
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

  pub fn count_edges_by_source_extractor(&self, source_extractor: &str) -> Result<usize> {
    let count: i64 = self.conn.query_row(
      "SELECT COUNT(*) FROM edges WHERE source_extractor = ?1",
      [source_extractor],
      |row| row.get(0),
    )?;
    Ok(count as usize)
  }

  pub fn get_edge(&self, src: &str, dst: &str, kind: &str) -> Result<Option<f32>> {
    let mut stmt = self
      .conn
      .prepare("SELECT confidence FROM edges WHERE src = ?1 AND dst = ?2 AND kind = ?3")?;
    let mut rows = stmt.query(params![src, dst, kind])?;
    if let Some(row) = rows.next()? {
      return Ok(Some(row.get(0)?));
    }
    Ok(None)
  }

  pub fn all_nodes(&self) -> Result<Vec<Node>> {
    let mut stmt = self
      .conn
      .prepare("SELECT id, kind, name, path, line FROM nodes ORDER BY id")?;
    let mut rows = stmt.query([])?;
    let mut nodes = Vec::new();
    while let Some(row) = rows.next()? {
      nodes.push(row_to_node(row)?);
    }
    Ok(nodes)
  }

  /// Nodes whose `kind` is one of `kinds`, ordered by id. One query per call.
  pub fn nodes_of_kinds(&self, kinds: &[&str]) -> Result<Vec<Node>> {
    if kinds.is_empty() {
      return Ok(Vec::new());
    }
    let placeholders = std::iter::repeat("?")
      .take(kinds.len())
      .collect::<Vec<_>>()
      .join(",");
    let sql = format!(
      "SELECT id, kind, name, path, line FROM nodes WHERE kind IN ({placeholders}) ORDER BY id"
    );
    let mut stmt = self.conn.prepare(&sql)?;
    let mut rows = stmt.query(rusqlite::params_from_iter(kinds.iter()))?;
    let mut nodes = Vec::new();
    while let Some(row) = rows.next()? {
      nodes.push(row_to_node(row)?);
    }
    Ok(nodes)
  }

  pub fn edges_of_kind(&self, kind: &str) -> Result<Vec<Edge>> {
    let mut stmt = self.conn.prepare(
      "SELECT src, dst, kind, confidence, source_extractor, source_path, source_line FROM edges WHERE kind = ?1 ORDER BY src, dst",
    )?;
    let mut rows = stmt.query([kind])?;
    let mut edges = Vec::new();
    while let Some(row) = rows.next()? {
      edges.push(row_to_edge(row)?);
    }
    Ok(edges)
  }

  pub fn all_edges(&self) -> Result<Vec<Edge>> {
    let mut stmt = self.conn.prepare(
      "SELECT src, dst, kind, confidence, source_extractor, source_path, source_line FROM edges ORDER BY src, dst, kind",
    )?;
    let mut rows = stmt.query([])?;
    let mut edges = Vec::new();
    while let Some(row) = rows.next()? {
      edges.push(row_to_edge(row)?);
    }
    Ok(edges)
  }

  pub fn get_node(&self, id: &str) -> Result<Option<Node>> {
    let mut stmt = self
      .conn
      .prepare("SELECT id, kind, name, path, line FROM nodes WHERE id = ?1")?;
    let mut rows = stmt.query([id])?;
    if let Some(row) = rows.next()? {
      return Ok(Some(row_to_node(row)?));
    }
    Ok(None)
  }

  /// Find nodes by exact id, name, or last qualifier (`::`, `#`, `.method`). Returns up to `limit` rows.
  pub fn find_nodes(&self, name: &str, limit: usize) -> Result<Vec<Node>> {
    let (colon, hash, dot) = find_suffix_patterns(name);
    let mut stmt = self.conn.prepare(&format!(
      "SELECT id, kind, name, path, line FROM nodes
       WHERE {FIND_MATCH_SQL}
       ORDER BY id
       LIMIT ?5",
    ))?;
    let mut rows = stmt.query(params![name, colon, hash, dot, limit as i64])?;
    let mut nodes = Vec::new();
    while let Some(row) = rows.next()? {
      nodes.push(row_to_node(row)?);
    }
    Ok(nodes)
  }

  pub fn count_matching_nodes(&self, name: &str) -> Result<usize> {
    let (colon, hash, dot) = find_suffix_patterns(name);
    let count: i64 = self.conn.query_row(
      &format!("SELECT COUNT(*) FROM nodes WHERE {FIND_MATCH_SQL}"),
      params![name, colon, hash, dot],
      |row| row.get(0),
    )?;
    Ok(count as usize)
  }

  /// Case-insensitive substring match on `id` and `name`.
  pub fn find_nodes_contains(&self, name: &str, limit: usize) -> Result<Vec<Node>> {
    let pattern = like_contains_pattern(name);
    let mut stmt = self.conn.prepare(
      "SELECT id, kind, name, path, line FROM nodes
       WHERE id LIKE ?1 ESCAPE '\\' OR name LIKE ?1 ESCAPE '\\'
       ORDER BY
         CASE
           WHEN name = ?2 THEN 0
           WHEN instr(lower(name), lower(?2)) = 1 THEN 1
           WHEN instr(lower(id), lower(?2)) > 0 THEN 2
           ELSE 3
         END,
         id
       LIMIT ?3",
    )?;
    let mut rows = stmt.query(params![pattern, name, limit as i64])?;
    let mut nodes = Vec::new();
    while let Some(row) = rows.next()? {
      nodes.push(row_to_node(row)?);
    }
    Ok(nodes)
  }

  pub fn count_matching_nodes_contains(&self, name: &str) -> Result<usize> {
    let pattern = like_contains_pattern(name);
    let count: i64 = self.conn.query_row(
      "SELECT COUNT(*) FROM nodes
       WHERE id LIKE ?1 ESCAPE '\\' OR name LIKE ?1 ESCAPE '\\'",
      params![pattern],
      |row| row.get(0),
    )?;
    Ok(count as usize)
  }

  pub fn edges_in(&self, dst: &str, kind: &str) -> Result<Vec<(Edge, Node)>> {
    let mut stmt = self.conn.prepare(
      "SELECT e.src, e.dst, e.kind, e.confidence, e.source_extractor, e.source_path, e.source_line, n.id, n.kind, n.name, n.path, n.line
       FROM edges e
       JOIN nodes n ON n.id = e.src
       WHERE e.dst = ?1 AND e.kind = ?2
       ORDER BY e.src",
    )?;
    let mut rows = stmt.query(params![dst, kind])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
      out.push((row_to_edge(row)?, row_to_neighbor_node(row, 7)?));
    }
    Ok(out)
  }

  pub fn edges_out(&self, src: &str, kind: &str) -> Result<Vec<(Edge, Node)>> {
    let mut stmt = self.conn.prepare(
      "SELECT e.src, e.dst, e.kind, e.confidence, e.source_extractor, e.source_path, e.source_line, n.id, n.kind, n.name, n.path, n.line
       FROM edges e
       JOIN nodes n ON n.id = e.dst
       WHERE e.src = ?1 AND e.kind = ?2
       ORDER BY e.dst",
    )?;
    let mut rows = stmt.query(params![src, kind])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
      out.push((row_to_edge(row)?, row_to_neighbor_node(row, 7)?));
    }
    Ok(out)
  }

  pub fn incident_edges(&self, id: &str, exclude_kinds: &[&str]) -> Result<Vec<IncidentEdge>> {
    let mut out = Vec::new();

    let mut stmt_in = self.conn.prepare(
      "SELECT e.src, e.dst, e.kind, e.confidence, e.source_extractor, e.source_path, e.source_line, n.id, n.kind, n.name, n.path, n.line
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
        neighbor: row_to_neighbor_node(&row, 7)?,
        direction: EdgeDirection::In,
      });
    }

    let mut stmt_out = self.conn.prepare(
      "SELECT e.src, e.dst, e.kind, e.confidence, e.source_extractor, e.source_path, e.source_line, n.id, n.kind, n.name, n.path, n.line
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
        neighbor: row_to_neighbor_node(&row, 7)?,
        direction: EdgeDirection::Out,
      });
    }

    Ok(out)
  }

  pub fn stats(&self) -> Result<GraphStats> {
    let mut nodes_by_kind = HashMap::new();
    let mut stmt = self
      .conn
      .prepare("SELECT kind, COUNT(*) FROM nodes GROUP BY kind")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
      let kind: String = row.get(0)?;
      let count: i64 = row.get(1)?;
      nodes_by_kind.insert(kind, count as usize);
    }

    let mut edges_by_kind = HashMap::new();
    let mut stmt = self
      .conn
      .prepare("SELECT kind, COUNT(*) FROM edges GROUP BY kind")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
      let kind: String = row.get(0)?;
      let count: i64 = row.get(1)?;
      edges_by_kind.insert(kind, count as usize);
    }

    let indexed_at = self.max_indexed_at()?;

    Ok(GraphStats {
      total_nodes: self.node_count()?,
      total_edges: self.edge_count()?,
      nodes_by_kind,
      edges_by_kind,
      indexed_at,
    })
  }

  /// Nodes that exist but lack the expected usage edge (CONTAINS/DEFINES do not count).
  pub fn coverage_holes(&self) -> Result<Vec<(Node, String)>> {
    let mut stmt = self.conn.prepare(
      "SELECT n.id, n.kind, n.name, n.path, n.line,
              CASE
                WHEN n.kind = 'route' THEN 'HANDLES'
                WHEN n.kind IN ('table', 'ch_table', 'collection') THEN 'READS|WRITES'
                WHEN n.kind = 'gql' THEN 'RESOLVES'
                ELSE ''
              END
       FROM nodes n
       WHERE
         (n.kind = 'route' AND NOT EXISTS (
           SELECT 1 FROM edges e
           WHERE e.kind = 'HANDLES' AND (e.src = n.id OR e.dst = n.id)
         ))
         OR
         (n.kind IN ('table', 'ch_table', 'collection') AND NOT EXISTS (
           SELECT 1 FROM edges e
           WHERE e.kind IN ('READS', 'WRITES') AND e.dst = n.id
         ))
         OR
         (n.kind = 'gql' AND NOT EXISTS (
           SELECT 1 FROM edges e
           WHERE e.kind = 'RESOLVES' AND e.src = n.id
         ))
       ORDER BY n.id",
    )?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
      let missing: String = row.get(5)?;
      out.push((row_to_node(row)?, missing));
    }
    Ok(out)
  }

  /// MAX(file_hashes.indexed_at), or None if the table is empty.
  pub fn max_indexed_at(&self) -> Result<Option<i64>> {
    let file_max: Option<i64> =
      self
        .conn
        .query_row("SELECT MAX(indexed_at) FROM file_hashes", [], |row| {
          row.get(0)
        })?;
    let run_at: Option<i64> = self
      .meta(LAST_INDEX_AT_KEY)?
      .and_then(|value| value.parse::<i64>().ok());
    Ok(match (file_max, run_at) {
      (Some(a), Some(b)) => Some(a.max(b)),
      (Some(a), None) => Some(a),
      (None, Some(b)) => Some(b),
      (None, None) => None,
    })
  }

  /// Fingerprint of the extractor sources that produced this graph, if known.
  pub fn extractor_fingerprint(&self) -> Result<Option<String>> {
    self.meta(EXTRACTOR_FP_KEY)
  }

  /// Record the extractor fingerprint after a successful index.
  pub fn set_extractor_fingerprint(&self, fingerprint: &str) -> Result<()> {
    self.set_meta(EXTRACTOR_FP_KEY, fingerprint)
  }

  /// Record that an `index` run completed, even when it found zero changed files.
  pub fn mark_index_run(&self) -> Result<()> {
    let now = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .map(|d| d.as_secs() as i64)
      .unwrap_or(0);
    self.set_meta(LAST_INDEX_AT_KEY, &now.to_string())
  }

  /// Record `last_index_at` and the phase/extractor timings in one transaction,
  /// after the graph write has committed.
  pub fn record_index_run(&self, timings: &IndexTimings) -> Result<()> {
    let now = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .map(|d| d.as_secs() as i64)
      .unwrap_or(0);
    let json = serde_json::to_string(timings).context("serialize index timings")?;
    let tx = self
      .conn
      .unchecked_transaction()
      .context("begin index meta transaction")?;
    tx.execute(
      "INSERT INTO meta (key, value) VALUES (?1, ?2)
       ON CONFLICT(key) DO UPDATE SET value = excluded.value",
      params![LAST_INDEX_AT_KEY, now.to_string()],
    )?;
    tx.execute(
      "INSERT INTO meta (key, value) VALUES (?1, ?2)
       ON CONFLICT(key) DO UPDATE SET value = excluded.value",
      params![LAST_INDEX_TIMINGS_KEY, json],
    )?;
    tx.commit().context("commit index meta transaction")?;
    Ok(())
  }

  /// Timings written by the last `index`, or `None` if no index ran yet.
  pub fn last_index_timings(&self) -> Result<Option<IndexTimings>> {
    let Some(value) = self.meta(LAST_INDEX_TIMINGS_KEY)? else {
      return Ok(None);
    };
    Ok(serde_json::from_str(&value).ok())
  }

  fn meta(&self, key: &str) -> Result<Option<String>> {
    let value: Option<String> = self
      .conn
      .query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
        row.get(0)
      })
      .ok();
    Ok(value)
  }

  fn set_meta(&self, key: &str, value: &str) -> Result<()> {
    self.conn.execute(
      "INSERT INTO meta (key, value) VALUES (?1, ?2)
       ON CONFLICT(key) DO UPDATE SET value = excluded.value",
      params![key, value],
    )?;
    Ok(())
  }
}

fn delete_paths_in(tx: &rusqlite::Transaction<'_>, paths: &[String]) -> Result<()> {
  for path in paths {
    tx.execute(
      "DELETE FROM edges WHERE src IN (SELECT id FROM nodes WHERE path = ?1)
       OR dst IN (SELECT id FROM nodes WHERE path = ?1)",
      [path],
    )?;
    tx.execute("DELETE FROM nodes WHERE path = ?1", [path])?;
  }
  Ok(())
}

fn insert_nodes(tx: &rusqlite::Transaction<'_>, nodes: &[Node]) -> Result<()> {
  let mut insert_node =
    tx.prepare("INSERT INTO nodes (id, kind, name, path, line) VALUES (?1, ?2, ?3, ?4, ?5)")?;
  for node in nodes {
    insert_node.execute(params![node.id, node.kind, node.name, node.path, node.line])?;
  }
  Ok(())
}

fn insert_edges(
  tx: &rusqlite::Transaction<'_>,
  edges: &[Edge],
  source_extractor: &str,
) -> Result<()> {
  let mut insert_edge = tx.prepare(
    "INSERT INTO edges (src, dst, kind, confidence, source_extractor, source_path, source_line)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
  )?;
  for edge in edges {
    insert_edge.execute(params![
      edge.src,
      edge.dst,
      edge.kind,
      edge.confidence,
      source_extractor,
      edge.source_path,
      edge.source_line,
    ])?;
  }
  Ok(())
}

/// Shared by `find_nodes` and `count_matching_nodes`. Params: `?1` name, `?2` `%::name`, `?3` `%#name`, `?4` `%.name`.
const FIND_MATCH_SQL: &str =
  "id = ?1 OR name = ?1 OR id LIKE ?2 OR id LIKE ?3 OR id LIKE ?4 OR name LIKE ?4";

fn find_suffix_patterns(name: &str) -> (String, String, String) {
  (
    format!("%::{name}"),
    format!("%#{name}"),
    format!("%.{name}"),
  )
}

/// SQL predicate for test/spec paths. Used to keep `route:` nodes pointing at
/// production handlers when a spec file defines the same path first.
fn test_path_condition(alias: &str) -> String {
  format!(
    "({alias}.path LIKE '%.spec.%' OR {alias}.path LIKE '%.test.%' \
     OR {alias}.path LIKE 'tests/%' OR {alias}.path LIKE '%/tests/%' \
     OR {alias}.path LIKE '%/__tests__/%' OR {alias}.path LIKE '%/__mocks__/%')"
  )
}

fn like_contains_pattern(name: &str) -> String {
  let mut escaped = String::with_capacity(name.len() + 2);
  escaped.push('%');
  for ch in name.chars() {
    if matches!(ch, '%' | '_' | '\\') {
      escaped.push('\\');
    }
    escaped.push(ch);
  }
  escaped.push('%');
  escaped
}

fn row_to_node(row: &rusqlite::Row<'_>) -> Result<Node> {
  Ok(Node {
    id: row.get(0)?,
    kind: row.get(1)?,
    name: row.get(2)?,
    path: row.get(3)?,
    line: row.get(4)?,
  })
}

fn row_to_edge(row: &rusqlite::Row<'_>) -> Result<Edge> {
  Ok(Edge {
    src: row.get(0)?,
    dst: row.get(1)?,
    kind: row.get(2)?,
    confidence: row.get(3)?,
    source_extractor: row.get(4)?,
    source_path: row.get(5)?,
    source_line: row.get(6)?,
  })
}

fn row_to_neighbor_node(row: &rusqlite::Row<'_>, offset: usize) -> Result<Node> {
  Ok(Node {
    id: row.get(offset)?,
    kind: row.get(offset + 1)?,
    name: row.get(offset + 2)?,
    path: row.get(offset + 3)?,
    line: row.get(offset + 4)?,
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

  fn sample_result() -> ExtractResult {
    ExtractResult {
      nodes: vec![
        Node {
          id: "fn:demo::a".to_owned(),
          kind: "fn".to_owned(),
          name: Some("a".to_owned()),
          path: Some("src/lib.rs".to_owned()),

          line: None,
        },
        Node {
          id: "fn:demo::b".to_owned(),
          kind: "fn".to_owned(),
          name: Some("b".to_owned()),
          path: Some("src/lib.rs".to_owned()),

          line: None,
        },
      ],
      edges: vec![Edge::new("fn:demo::a", "fn:demo::b", "CALLS", 0.9)],
    }
  }

  #[test]
  fn coverage_holes_keep_the_node_line() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let result = ExtractResult {
      nodes: vec![Node {
        id: "route:GET /health".to_owned(),
        kind: "route".to_owned(),
        name: Some("GET /health".to_owned()),
        path: Some("src/main.rs".to_owned()),
        line: Some(12),
      }],
      edges: vec![],
    };
    let mut store = GraphStore::open(&path).unwrap();
    store.replace_all(&result, "express-routes").unwrap();
    let holes = store.coverage_holes().unwrap();
    assert_eq!(holes.len(), 1);
    assert_eq!(holes[0].0.line, Some(12));
    assert_eq!(holes[0].1, "HANDLES");
    let _ = fs::remove_file(&path);
  }

  #[test]
  fn roundtrip_replace_all() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);

    let result = sample_result();

    let mut store = GraphStore::open(&path).unwrap();
    store.replace_all(&result, "rust-core").unwrap();
    assert_eq!(store.node_count().unwrap(), 2);
    assert_eq!(store.edge_count().unwrap(), 1);

    let mut store2 = GraphStore::open(&path).unwrap();
    store2
      .replace_all(&ExtractResult::default(), "rust-core")
      .unwrap();
    assert_eq!(store2.node_count().unwrap(), 0);
    assert_eq!(store2.edge_count().unwrap(), 0);

    let _ = fs::remove_file(&path);
  }

  #[test]
  fn all_edges_loads_source_extractor() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);

    let mut store = GraphStore::open(&path).unwrap();
    store.replace_all(&sample_result(), "rust-core").unwrap();
    let edges = store.all_edges().unwrap();
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].source_extractor.as_deref(), Some("rust-core"));

    let _ = fs::remove_file(&path);
  }

  #[test]
  fn file_hashes_roundtrip() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);

    let mut store = GraphStore::open(&path).unwrap();
    store
      .upsert_file_hashes(&[
        ("src/lib.rs".to_owned(), "hash1".to_owned()),
        ("src/main.rs".to_owned(), "hash2".to_owned()),
      ])
      .unwrap();

    let hashes = store.all_file_hashes().unwrap();
    assert_eq!(hashes.len(), 2);
    assert_eq!(hashes.get("src/lib.rs"), Some(&"hash1".to_owned()));

    store
      .delete_file_hashes(&["src/main.rs".to_owned()])
      .unwrap();
    let hashes = store.all_file_hashes().unwrap();
    assert_eq!(hashes.len(), 1);

    let _ = fs::remove_file(&path);
  }

  #[test]
  fn delete_by_paths_cascades_edges() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);

    let result = ExtractResult {
      nodes: vec![
        Node {
          id: "fn:demo::a".to_owned(),
          kind: "fn".to_owned(),
          name: Some("a".to_owned()),
          path: Some("src/a.rs".to_owned()),

          line: None,
        },
        Node {
          id: "fn:demo::b".to_owned(),
          kind: "fn".to_owned(),
          name: Some("b".to_owned()),
          path: Some("src/b.rs".to_owned()),

          line: None,
        },
      ],
      edges: vec![Edge::new("fn:demo::a", "fn:demo::b", "CALLS", 0.9)],
    };

    let mut store = GraphStore::open(&path).unwrap();
    store.replace_all(&result, "rust-core").unwrap();
    store.delete_by_paths(&["src/a.rs".to_owned()]).unwrap();

    assert_eq!(store.node_count().unwrap(), 1);
    assert_eq!(store.edge_count().unwrap(), 0);
    assert!(store.get_node("fn:demo::b").unwrap().is_some());

    let _ = fs::remove_file(&path);
  }

  #[test]
  fn upsert_graph_updates_existing() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);

    let mut store = GraphStore::open(&path).unwrap();
    store.replace_all(&sample_result(), "rust-core").unwrap();

    let updated = ExtractResult {
      nodes: vec![Node {
        id: "fn:demo::a".to_owned(),
        kind: "fn".to_owned(),
        name: Some("a_renamed".to_owned()),
        path: Some("src/lib.rs".to_owned()),

        line: None,
      }],
      edges: vec![],
    };
    store.upsert_graph(&updated, "rust-core").unwrap();

    let node = store.get_node("fn:demo::a").unwrap().unwrap();
    assert_eq!(node.name, Some("a_renamed".to_owned()));
    assert_eq!(store.node_count().unwrap(), 2);

    let _ = fs::remove_file(&path);
  }

  #[test]
  fn upsert_graph_prefers_non_test_path() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);

    let mut store = GraphStore::open(&path).unwrap();
    let spec = ExtractResult {
      nodes: vec![Node {
        id: "route:GET /ping".to_owned(),
        kind: "route".to_owned(),
        name: Some("GET /ping".to_owned()),
        path: Some("tests/ping.spec.js".to_owned()),
        line: Some(3),
      }],
      edges: vec![],
    };
    let source = ExtractResult {
      nodes: vec![Node {
        id: "route:GET /ping".to_owned(),
        kind: "route".to_owned(),
        name: Some("GET /ping".to_owned()),
        path: Some("src/routes/ping.js".to_owned()),
        line: Some(9),
      }],
      edges: vec![],
    };
    store.upsert_graph(&spec, "express-routes").unwrap();
    store.upsert_graph(&source, "express-routes").unwrap();

    let node = store.get_node("route:GET /ping").unwrap().unwrap();
    assert_eq!(node.path.as_deref(), Some("src/routes/ping.js"));
    assert_eq!(node.line, Some(9));

    let _ = fs::remove_file(&path);
  }

  #[test]
  fn v1_schema_migrates_to_v2() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);

    let conn = Connection::open(&path).unwrap();
    conn
      .execute_batch(
        "
      CREATE TABLE schema_version (version INTEGER NOT NULL);
      INSERT INTO schema_version (version) VALUES (1);
      CREATE TABLE nodes (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL,
        name TEXT,
        path TEXT
      );
      CREATE TABLE edges (
        src TEXT NOT NULL,
        dst TEXT NOT NULL,
        kind TEXT NOT NULL,
        confidence REAL NOT NULL,
        source_extractor TEXT,
        PRIMARY KEY (src, dst, kind)
      );
      ",
      )
      .unwrap();
    conn.close().unwrap();

    let store = GraphStore::open(&path).unwrap();
    let hashes = store.all_file_hashes().unwrap();
    assert!(hashes.is_empty());

    let _ = fs::remove_file(&path);
  }

  #[test]
  fn nodes_with_paths_and_edges_touching() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);

    let mut store = GraphStore::open(&path).unwrap();
    store.replace_all(&sample_result(), "rust-core").unwrap();

    let nodes = store.nodes_with_paths(&["src/lib.rs".to_owned()]).unwrap();
    assert_eq!(nodes.len(), 2);

    let ids: Vec<String> = nodes.iter().map(|n| n.id.clone()).collect();
    let edges = store.edges_touching_nodes(&ids).unwrap();
    assert_eq!(edges.len(), 1);

    let _ = fs::remove_file(&path);
  }

  #[test]
  fn dependent_paths_returns_callers_not_in_changed_set() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);

    let result = ExtractResult {
      nodes: vec![
        Node {
          id: "fn:demo::caller".to_owned(),
          kind: "fn".to_owned(),
          name: Some("caller".to_owned()),
          path: Some("src/api.rs".to_owned()),

          line: None,
        },
        Node {
          id: "fn:demo::callee".to_owned(),
          kind: "fn".to_owned(),
          name: Some("callee".to_owned()),
          path: Some("src/helper.rs".to_owned()),

          line: None,
        },
      ],
      edges: vec![Edge::new(
        "fn:demo::caller",
        "fn:demo::callee",
        "CALLS",
        0.9,
      )],
    };

    let mut store = GraphStore::open(&path).unwrap();
    store.replace_all(&result, "rust-core").unwrap();

    let dependents = store
      .dependent_paths(&["src/helper.rs".to_owned()], &["CALLS", "IMPORTS"])
      .unwrap();
    assert_eq!(dependents, vec!["src/api.rs".to_owned()]);

    let none = store
      .dependent_paths(&["src/api.rs".to_owned()], &["CALLS", "IMPORTS"])
      .unwrap();
    assert!(none.is_empty());

    let _ = fs::remove_file(&path);
  }

  #[test]
  fn dependent_paths_follows_imports_chain_two_hops() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);

    let result = ExtractResult {
      nodes: vec![
        Node {
          id: "mod:src/a".to_owned(),
          kind: "mod".to_owned(),
          name: Some("a".to_owned()),
          path: Some("src/a.ts".to_owned()),

          line: None,
        },
        Node {
          id: "mod:src/b".to_owned(),
          kind: "mod".to_owned(),
          name: Some("b".to_owned()),
          path: Some("src/b.ts".to_owned()),

          line: None,
        },
        Node {
          id: "mod:src/c".to_owned(),
          kind: "mod".to_owned(),
          name: Some("c".to_owned()),
          path: Some("src/c.ts".to_owned()),

          line: None,
        },
      ],
      edges: vec![
        Edge::new("mod:src/a", "mod:src/b", "IMPORTS", 0.9),
        Edge::new("mod:src/b", "mod:src/c", "IMPORTS", 0.9),
      ],
    };

    let mut store = GraphStore::open(&path).unwrap();
    store.replace_all(&result, "typescript-core").unwrap();

    let kinds: &[&str] = &["CALLS", "IMPORTS"];
    let from_leaf = store
      .dependent_paths(&["src/c.ts".to_owned()], kinds)
      .unwrap();
    assert_eq!(
      from_leaf,
      vec!["src/a.ts".to_owned(), "src/b.ts".to_owned()]
    );

    let from_mid = store
      .dependent_paths(&["src/b.ts".to_owned()], kinds)
      .unwrap();
    assert_eq!(from_mid, vec!["src/a.ts".to_owned()]);

    let from_root = store
      .dependent_paths(&["src/a.ts".to_owned()], kinds)
      .unwrap();
    assert!(from_root.is_empty());

    let _ = fs::remove_file(&path);
  }
}
