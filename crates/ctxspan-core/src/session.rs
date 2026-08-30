use std::path::Path;

use anyhow::Result;

use crate::memory::MemoryGraph;
use crate::query::{
  blast_radius_with_memory, neighbors_with_memory, route_to_data_with_memory, BlastRadiusResponse,
  CalleesResponse, CallersResponse, EnvUsageResponse, FindResponse, GraphQuery, NeighborsResponse,
  ReferencesResponse, ResolveResult, RouteToDataResponse, StatsResponse,
};
use crate::store::GraphStore;

pub struct GraphSession {
  query: GraphQuery,
  memory: MemoryGraph,
}

impl GraphSession {
  pub fn open(graph_db_path: &Path) -> Result<Self> {
    let query = GraphQuery::open(graph_db_path)?;
    let memory = MemoryGraph::from_store(query.store())?;
    Ok(Self { query, memory })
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

  pub fn callers(&self, name: &str, limit: usize) -> Result<CallersResponse> {
    self.query.callers(name, limit)
  }

  pub fn callees(&self, name: &str, limit: usize) -> Result<CalleesResponse> {
    self.query.callees(name, limit)
  }

  pub fn references(&self, name: &str, limit: usize) -> Result<ReferencesResponse> {
    self.query.references(name, limit)
  }

  pub fn stats(&self) -> Result<StatsResponse> {
    self.query.stats()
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
        },
        Node {
          id: "fn:demo::b".to_owned(),
          kind: "fn".to_owned(),
          name: Some("b".to_owned()),
          path: Some("src/lib.rs".to_owned()),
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
}
