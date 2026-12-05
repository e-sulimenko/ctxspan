use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rusqlite::{Error as SqlError, ErrorCode};

use crate::impact::{ImpactQuery, ImpactResponse};
use crate::memory::{MemoryGraph, PathDirection};
use crate::query::{
  blast_radius_with_memory, cycles_from_memory, hubs_from_memory, module_path_from_memory,
  modules_from_memory, neighbors_with_memory, route_to_data_with_memory, shortest_path_from_memory,
  BlastRadiusResponse, CalleesResponse, CallersResponse, CoverageResponse, CyclesResponse,
  EnvUsageResponse, FindMode, FindResponse, GraphQuery, HubsResponse, ModulePathResponse,
  ModulesResponse, NeighborsResponse, PathResponse, ReferencesResponse, ResolveResult,
  RouteToDataResponse, StatsResponse,
};
use crate::store::GraphStore;

const STALE_RETRY_ATTEMPTS: u32 = 4;
const STALE_RETRY_BASE_MS: u64 = 50;

pub struct GraphSession {
  graph_db: PathBuf,
  serve_started_at: i64,
  memory_indexed_at: Option<i64>,
  memory_loaded_at: i64,
  query: GraphQuery,
  memory: MemoryGraph,
}

fn unix_now_secs() -> i64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map(|d| d.as_secs() as i64)
    .unwrap_or(0)
}

fn is_sqlite_busy(err: &anyhow::Error) -> bool {
  err.chain().any(|cause| {
    matches!(
      cause.downcast_ref::<SqlError>(),
      Some(SqlError::SqliteFailure(f, _))
        if matches!(f.code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
    )
  })
}

fn retry_busy<T>(mut op: impl FnMut() -> Result<T>) -> Result<T> {
  let mut last = None;
  for attempt in 0..STALE_RETRY_ATTEMPTS {
    match op() {
      Ok(value) => return Ok(value),
      Err(err) if is_sqlite_busy(&err) && attempt + 1 < STALE_RETRY_ATTEMPTS => {
        thread::sleep(Duration::from_millis(
          STALE_RETRY_BASE_MS * u64::from(attempt + 1),
        ));
        last = Some(err);
      }
      Err(err) => return Err(err),
    }
  }
  Err(last.expect("retry loop exhausted"))
}

impl GraphSession {
  pub fn open(graph_db_path: &Path) -> Result<Self> {
    Self::open_with_started(graph_db_path, unix_now_secs())
  }

  fn open_with_started(graph_db_path: &Path, serve_started_at: i64) -> Result<Self> {
    let graph_db = graph_db_path.to_path_buf();
    let query = GraphQuery::open(&graph_db)?;
    let memory = MemoryGraph::from_store(query.store())?;
    let memory_indexed_at = query.store().max_indexed_at()?;
    Ok(Self {
      graph_db,
      serve_started_at,
      memory_indexed_at,
      memory_loaded_at: unix_now_secs(),
      query,
      memory,
    })
  }

  /// Rebuild petgraph from SQLite when `MAX(file_hashes.indexed_at)` changed.
  pub fn refresh_if_stale(&mut self) -> Result<()> {
    let current = retry_busy(|| {
      let store = GraphStore::open(&self.graph_db)?;
      store.max_indexed_at()
    })?;
    if current != self.memory_indexed_at {
      let started = self.serve_started_at;
      let path = self.graph_db.clone();
      *self = retry_busy(|| Self::open_with_started(&path, started))?;
    }
    Ok(())
  }

  pub(crate) fn store(&self) -> &GraphStore {
    self.query.store()
  }

  pub(crate) fn resolve(&self, name: &str) -> Result<ResolveResult> {
    self.query.resolve(name)
  }

  pub fn find(&self, name: &str, limit: usize) -> Result<FindResponse> {
    self.query.find(name, limit)
  }

  pub fn find_with_mode(&self, name: &str, limit: usize, mode: FindMode) -> Result<FindResponse> {
    self.query.find_with_mode(name, limit, mode)
  }

  pub fn callers(&self, name: &str, limit: usize) -> Result<CallersResponse> {
    self.query.callers(name, limit)
  }

  pub fn callees(&self, name: &str, limit: usize) -> Result<CalleesResponse> {
    self.query.callees(name, limit)
  }

  pub fn references(&self, name: &str, limit: usize) -> Result<ReferencesResponse> {
    self.query.references(name, limit)
  }

  pub fn explain(&self, name: &str, limit: usize) -> Result<crate::explain::ExplainResponse> {
    self.query.explain(name, limit)
  }

  pub fn stats(&self) -> Result<StatsResponse> {
    let mut stats = self.query.stats()?;
    stats.serve_started_at = Some(self.serve_started_at);
    stats.memory_loaded_at = Some(self.memory_loaded_at);
    Ok(stats)
  }

  pub fn coverage(&self, limit: usize) -> Result<CoverageResponse> {
    self.query.coverage(limit)
  }

  pub fn coverage_including_tests(&self, limit: usize) -> Result<CoverageResponse> {
    self.query.coverage_including_tests(limit)
  }

  pub fn neighbors(
    &self,
    name: &str,
    depth: usize,
    edge_kinds: Option<Vec<String>>,
    limit: usize,
  ) -> Result<NeighborsResponse> {
    neighbors_with_memory(
      self.query.store(),
      &self.memory,
      name,
      depth,
      edge_kinds,
      limit,
    )
  }

  pub fn blast_radius(
    &self,
    name: &str,
    depth: usize,
    edge_kinds: Option<Vec<String>>,
    limit: usize,
  ) -> Result<BlastRadiusResponse> {
    blast_radius_with_memory(
      self.query.store(),
      &self.memory,
      name,
      depth,
      edge_kinds,
      limit,
    )
  }

  pub fn env_usage(&self, name: &str, limit: usize) -> Result<EnvUsageResponse> {
    self.query.env_usage(name, limit)
  }

  pub fn route_to_data(
    &self,
    name: &str,
    depth: usize,
    edge_kinds: Option<Vec<String>>,
    limit: usize,
  ) -> Result<RouteToDataResponse> {
    route_to_data_with_memory(
      self.query.store(),
      &self.memory,
      name,
      depth,
      edge_kinds,
      limit,
    )
  }

  /// Change → possibly affected nodes (incoming dependents + outgoing effects).
  pub fn impact(&self, query: &ImpactQuery) -> Result<ImpactResponse> {
    crate::impact::impact_with_memory(self.query.store(), &self.memory, query)
  }

  /// Cross-repo phase: run the same two passes from explicit seed nodes.
  pub(crate) fn impact_from_seeds(
    &self,
    query: &ImpactQuery,
    seeds: &[crate::graph::Node],
  ) -> Result<crate::impact::ImpactWalk> {
    crate::impact::run_impact_walk(self.query.store(), &self.memory, query, seeds)
  }

  pub fn cycles(&self, kind: &str, limit: usize) -> Result<CyclesResponse> {
    Ok(cycles_from_memory(&self.memory, kind, limit))
  }

  pub fn hubs(&self) -> Result<HubsResponse> {
    Ok(hubs_from_memory(&self.memory))
  }

  pub fn modules(&self, limit: usize) -> Result<ModulesResponse> {
    Ok(modules_from_memory(&self.memory, limit))
  }

  pub fn module_path(&self, from: &str, to: &str) -> Result<ModulePathResponse> {
    module_path_from_memory(self.query.store(), &self.memory, from, to)
  }

  pub fn shortest_path(
    &self,
    from: &str,
    to: &str,
    edge_kinds: Option<Vec<String>>,
    direction: PathDirection,
    max_hops: usize,
  ) -> Result<PathResponse> {
    shortest_path_from_memory(
      self.query.store(),
      &self.memory,
      from,
      to,
      edge_kinds,
      direction,
      max_hops,
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::extractor::ExtractResult;
  use crate::graph::{Edge, Node};
  use crate::store::GraphStore;
  use crate::DEFAULT_LIMIT;
  use std::fs;
  use std::time::{SystemTime, UNIX_EPOCH};

  fn temp_db_path() -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
      "ctxspan-session-{}-{}",
      std::process::id(),
      SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ))
  }

  fn sample_graph() -> ExtractResult {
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
  fn session_find_and_neighbors() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);

    let mut store = GraphStore::open(&path).unwrap();
    store.replace_all(&sample_graph(), "test").unwrap();

    let session = GraphSession::open(&path).unwrap();
    let found = session.find("b", DEFAULT_LIMIT).unwrap();
    assert_eq!(found.matches.len(), 1);

    let neighbors = session.neighbors("a", 1, None, DEFAULT_LIMIT).unwrap();
    assert_eq!(neighbors.nodes.len(), 2);

    let blast = session.blast_radius("b", 1, None, DEFAULT_LIMIT).unwrap();
    assert_eq!(blast.origin.as_deref(), Some("fn:demo::b"));
    assert!(blast.nodes.iter().any(|n| n.id == "fn:demo::a"));
    assert!(blast.summary.starts_with("possibly_affected:"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn session_explain_reads_memory_store() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);

    let mut store = GraphStore::open(&path).unwrap();
    store.replace_all(&sample_graph(), "test").unwrap();

    let session = GraphSession::open(&path).unwrap();
    let resp = session.explain("b", DEFAULT_LIMIT).unwrap();
    assert_eq!(
      resp.node.as_ref().map(|node| node.id.as_str()),
      Some("fn:demo::b")
    );
    assert_eq!(resp.symbol.status, "ok");
    assert_eq!(resp.incoming.len(), 1);
    assert_eq!(resp.incoming_total, 1);

    let _ = fs::remove_file(path);
  }
}
