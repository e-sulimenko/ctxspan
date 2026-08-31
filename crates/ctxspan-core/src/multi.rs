use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use ctxspan_config::Config;

use crate::memory::{
  effective_blast_radius_edge_kinds, effective_edge_kinds, effective_route_to_data_edge_kinds,
};
use crate::query::{
  node_ref, BlastRadiusResponse, CalleesResponse, CallersResponse, CoverageHole, CoverageResponse,
  CoverageSummary, EnvUsageResponse, FindResponse, GraphStats, NeighborsResponse, NodeRef,
  ReferencesResponse, ResolveResult, RouteToDataResponse, StatsResponse, SymbolResponse,
  BLAST_RADIUS_ADVISORY,
};
use crate::session::GraphSession;

#[derive(Debug, Clone)]
pub struct GraphMeta {
  pub root: PathBuf,
  pub config: PathBuf,
  pub graph_db: PathBuf,
}

pub struct MultiGraph {
  graphs: Vec<(GraphMeta, GraphSession)>,
}

enum MultiResolve<'a> {
  Unique(&'a GraphMeta, &'a GraphSession),
  Ambiguous(Vec<NodeRef>),
  NotFound,
}

impl GraphMeta {
  pub fn from_config_yaml(config_path: &PathBuf) -> Result<Self> {
    if !config_path.exists() {
      bail!(
        "config not found at {}; run `ctxspan init` first",
        config_path.display()
      );
    }
    let config_path = fs::canonicalize(config_path)
      .with_context(|| format!("resolve config {}", config_path.display()))?;
    let config = Config::load(&config_path)?;
    let root = config.repo_root(&config_path)?;
    let graph_db = config.graph_db_path(&config_path);
    Ok(Self {
      root,
      config: config_path,
      graph_db,
    })
  }
}

impl MultiGraph {
  pub fn open(config_paths: &[PathBuf]) -> Result<Self> {
    if config_paths.is_empty() {
      bail!("at least one --config is required");
    }
    let metas = config_paths
      .iter()
      .map(GraphMeta::from_config_yaml)
      .collect::<Result<Vec<_>>>()?;
    Self::open_metas(metas)
  }

  pub fn open_metas(metas: Vec<GraphMeta>) -> Result<Self> {
    if metas.is_empty() {
      bail!("at least one graph is required");
    }
    let mut graphs = Vec::with_capacity(metas.len());
    for meta in metas {
      let session = GraphSession::open(&meta.graph_db)?;
      graphs.push((meta, session));
    }
    Ok(Self { graphs })
  }

  pub fn len(&self) -> usize {
    self.graphs.len()
  }

  pub fn is_empty(&self) -> bool {
    self.graphs.is_empty()
  }

  /// Reopen each GraphSession whose SQLite `MAX(indexed_at)` changed.
  pub fn refresh_if_stale(&mut self) -> Result<()> {
    for (_, session) in &mut self.graphs {
      session.refresh_if_stale()?;
    }
    Ok(())
  }

  fn is_multi(&self) -> bool {
    self.graphs.len() > 1
  }

  fn root_display(meta: &GraphMeta) -> String {
    meta.root.display().to_string()
  }

  fn config_display(meta: &GraphMeta) -> String {
    meta.config.display().to_string()
  }

  fn root_matches(meta: &GraphMeta, filter: &str) -> bool {
    let display = Self::root_display(meta);
    display == filter || display.contains(filter)
  }

  fn multi_root(&self, meta: &GraphMeta) -> Option<String> {
    if self.is_multi() {
      Some(Self::root_display(meta))
    } else {
      None
    }
  }

  fn filtered(&self, root: Option<&str>) -> impl Iterator<Item = &(GraphMeta, GraphSession)> + '_ {
    let root = root.map(str::to_owned);
    self
      .graphs
      .iter()
      .filter(move |(meta, _)| match root.as_deref() {
        None => true,
        Some(filter) => Self::root_matches(meta, filter),
      })
  }

  fn resolve(&self, name: &str, root: Option<&str>) -> Result<MultiResolve<'_>> {
    let mut uniques: Vec<(&GraphMeta, &GraphSession, String)> = Vec::new();
    let mut extra: Vec<NodeRef> = Vec::new();

    for (meta, session) in self.filtered(root) {
      match session.resolve(name)? {
        ResolveResult::Unique(id) => uniques.push((meta, session, id)),
        ResolveResult::Ambiguous(nodes) => {
          let stamp = self.multi_root(meta);
          extra.extend(nodes.into_iter().map(|n| {
            let mut nr = node_ref(n);
            attach_root(&mut nr, stamp.as_deref());
            nr
          }));
        }
        ResolveResult::NotFound => {}
      }
    }

    if uniques.len() == 1 && extra.is_empty() {
      let (meta, session, _) = uniques[0];
      return Ok(MultiResolve::Unique(meta, session));
    }
    if uniques.is_empty() && extra.is_empty() {
      return Ok(MultiResolve::NotFound);
    }

    let mut candidates = Vec::new();
    for (meta, session, id) in uniques {
      let mut nr = session
        .store()
        .get_node(&id)?
        .map(node_ref)
        .with_context(|| format!("resolved id {id} missing from graph"))?;
      attach_root(&mut nr, self.multi_root(meta).as_deref());
      candidates.push(nr);
    }
    candidates.extend(extra);
    Ok(MultiResolve::Ambiguous(candidates))
  }

  pub fn find(&mut self, name: &str, limit: usize, root: Option<&str>) -> Result<FindResponse> {
    self.refresh_if_stale()?;
    let mut matches = Vec::new();
    let mut partial = false;
    for (meta, session) in self.filtered(root) {
      if matches.len() >= limit {
        partial = true;
        break;
      }
      let remaining = limit - matches.len();
      let resp = session.find(name, remaining)?;
      if resp.partial {
        partial = true;
      }
      let stamp = self.multi_root(meta);
      for mut m in resp.matches {
        attach_root(&mut m, stamp.as_deref());
        matches.push(m);
      }
    }
    Ok(FindResponse {
      query: name.to_owned(),
      partial,
      matches,
    })
  }

  pub fn callers(
    &mut self,
    name: &str,
    limit: usize,
    root: Option<&str>,
  ) -> Result<CallersResponse> {
    self.refresh_if_stale()?;
    match self.resolve(name, root)? {
      MultiResolve::Unique(meta, session) => {
        let mut resp = session.callers(name, limit)?;
        let stamp = self.multi_root(meta);
        attach_root_symbol(&mut resp.symbol, stamp.as_deref());
        for n in &mut resp.callers {
          attach_root(n, stamp.as_deref());
        }
        Ok(resp)
      }
      MultiResolve::Ambiguous(candidates) => Ok(CallersResponse {
        symbol: ambiguous_symbol(name, candidates),
        callers: Vec::new(),
      }),
      MultiResolve::NotFound => Ok(CallersResponse {
        symbol: not_found_symbol(name),
        callers: Vec::new(),
      }),
    }
  }

  pub fn callees(
    &mut self,
    name: &str,
    limit: usize,
    root: Option<&str>,
  ) -> Result<CalleesResponse> {
    self.refresh_if_stale()?;
    match self.resolve(name, root)? {
      MultiResolve::Unique(meta, session) => {
        let mut resp = session.callees(name, limit)?;
        let stamp = self.multi_root(meta);
        attach_root_symbol(&mut resp.symbol, stamp.as_deref());
        for n in &mut resp.callees {
          attach_root(n, stamp.as_deref());
        }
        Ok(resp)
      }
      MultiResolve::Ambiguous(candidates) => Ok(CalleesResponse {
        symbol: ambiguous_symbol(name, candidates),
        callees: Vec::new(),
      }),
      MultiResolve::NotFound => Ok(CalleesResponse {
        symbol: not_found_symbol(name),
        callees: Vec::new(),
      }),
    }
  }

  pub fn references(
    &mut self,
    name: &str,
    limit: usize,
    root: Option<&str>,
  ) -> Result<ReferencesResponse> {
    self.refresh_if_stale()?;
    match self.resolve(name, root)? {
      MultiResolve::Unique(meta, session) => {
        let mut resp = session.references(name, limit)?;
        attach_root_symbol(&mut resp.symbol, self.multi_root(meta).as_deref());
        Ok(resp)
      }
      MultiResolve::Ambiguous(candidates) => Ok(ReferencesResponse {
        symbol: ambiguous_symbol(name, candidates),
        references: Vec::new(),
      }),
      MultiResolve::NotFound => Ok(ReferencesResponse {
        symbol: not_found_symbol(name),
        references: Vec::new(),
      }),
    }
  }

  pub fn stats(&mut self, root: Option<&str>) -> Result<StatsResponse> {
    self.refresh_if_stale()?;
    let selected: Vec<(&GraphMeta, StatsResponse)> = self
      .filtered(root)
      .map(|(meta, session)| session.stats().map(|s| (meta, s)))
      .collect::<Result<Vec<_>>>()?;

    if selected.len() == 1 && !self.is_multi() {
      return Ok(selected.into_iter().next().unwrap().1);
    }
    if selected.len() <= 1 {
      return Ok(
        selected
          .into_iter()
          .next()
          .map(|(_, s)| s)
          .unwrap_or_else(empty_stats),
      );
    }

    let mut total_nodes = 0;
    let mut total_edges = 0;
    let mut nodes = HashMap::new();
    let mut edges = HashMap::new();
    let mut indexed_ats = Vec::new();
    let mut serve_started_ats = Vec::new();
    let mut memory_loaded_ats = Vec::new();
    let mut graphs = Vec::with_capacity(selected.len());

    for (meta, s) in selected {
      total_nodes += s.total_nodes;
      total_edges += s.total_edges;
      merge_counts(&mut nodes, &s.nodes);
      merge_counts(&mut edges, &s.edges);
      if let Some(ts) = s.indexed_at {
        indexed_ats.push(ts);
      }
      if let Some(ts) = s.serve_started_at {
        serve_started_ats.push(ts);
      }
      if let Some(ts) = s.memory_loaded_at {
        memory_loaded_ats.push(ts);
      }
      graphs.push(GraphStats {
        root: Self::root_display(meta),
        config: Self::config_display(meta),
        total_nodes: s.total_nodes,
        total_edges: s.total_edges,
        nodes: s.nodes,
        edges: s.edges,
        indexed_at: s.indexed_at,
        index_age_seconds: s.index_age_seconds,
        serve_started_at: s.serve_started_at,
        memory_loaded_at: s.memory_loaded_at,
      });
    }

    let (indexed_at, index_age_seconds) = age_from_indexed_at(indexed_ats.into_iter().min());
    Ok(StatsResponse {
      total_nodes,
      total_edges,
      nodes,
      edges,
      indexed_at,
      index_age_seconds,
      graphs: Some(graphs),
      serve_started_at: serve_started_ats.into_iter().min(),
      memory_loaded_at: memory_loaded_ats.into_iter().max(),
    })
  }

  pub fn coverage(&mut self, limit: usize, root: Option<&str>) -> Result<CoverageResponse> {
    self.refresh_if_stale()?;
    let mut summary = CoverageSummary::default();
    let mut holes = Vec::new();
    for (meta, session) in self.filtered(root) {
      let resp = session.coverage(limit)?;
      summary.add(&resp.summary);
      let stamp = self.multi_root(meta);
      for mut hole in resp.holes {
        if holes.len() >= limit {
          continue;
        }
        attach_root_hole(&mut hole, stamp.as_deref());
        holes.push(hole);
      }
    }
    Ok(CoverageResponse { summary, holes })
  }

  pub fn neighbors(
    &mut self,
    name: &str,
    depth: usize,
    edge_kinds: Option<Vec<String>>,
    limit: usize,
    root: Option<&str>,
  ) -> Result<NeighborsResponse> {
    self.refresh_if_stale()?;
    match self.resolve(name, root)? {
      MultiResolve::Unique(meta, session) => {
        let mut resp = session.neighbors(name, depth, edge_kinds, limit)?;
        let stamp = self.multi_root(meta);
        attach_root_symbol(&mut resp.symbol, stamp.as_deref());
        for n in &mut resp.nodes {
          attach_root(n, stamp.as_deref());
        }
        Ok(resp)
      }
      MultiResolve::Ambiguous(candidates) => {
        let (edge_kind_labels, _) = effective_edge_kinds(edge_kinds);
        Ok(NeighborsResponse {
          symbol: ambiguous_symbol(name, candidates),
          depth,
          edge_kinds: edge_kind_labels,
          nodes: Vec::new(),
          edges: Vec::new(),
        })
      }
      MultiResolve::NotFound => {
        let (edge_kind_labels, _) = effective_edge_kinds(edge_kinds);
        Ok(NeighborsResponse {
          symbol: not_found_symbol(name),
          depth,
          edge_kinds: edge_kind_labels,
          nodes: Vec::new(),
          edges: Vec::new(),
        })
      }
    }
  }

  pub fn blast_radius(
    &mut self,
    name: &str,
    depth: usize,
    edge_kinds: Option<Vec<String>>,
    limit: usize,
    root: Option<&str>,
  ) -> Result<BlastRadiusResponse> {
    self.refresh_if_stale()?;
    match self.resolve(name, root)? {
      MultiResolve::Unique(meta, session) => {
        let mut resp = session.blast_radius(name, depth, edge_kinds, limit)?;
        let stamp = self.multi_root(meta);
        attach_root_symbol(&mut resp.symbol, stamp.as_deref());
        for n in &mut resp.nodes {
          attach_root(n, stamp.as_deref());
        }
        Ok(resp)
      }
      MultiResolve::Ambiguous(candidates) => {
        let (edge_kind_labels, _) = effective_blast_radius_edge_kinds(edge_kinds);
        Ok(BlastRadiusResponse {
          symbol: ambiguous_symbol(name, candidates),
          origin: None,
          summary: "possibly_affected: 0 nodes".to_owned(),
          depth,
          edge_kinds: edge_kind_labels,
          nodes: Vec::new(),
          edges: Vec::new(),
          advisory: BLAST_RADIUS_ADVISORY.to_owned(),
        })
      }
      MultiResolve::NotFound => {
        let (edge_kind_labels, _) = effective_blast_radius_edge_kinds(edge_kinds);
        Ok(BlastRadiusResponse {
          symbol: not_found_symbol(name),
          origin: None,
          summary: "possibly_affected: 0 nodes".to_owned(),
          depth,
          edge_kinds: edge_kind_labels,
          nodes: Vec::new(),
          edges: Vec::new(),
          advisory: BLAST_RADIUS_ADVISORY.to_owned(),
        })
      }
    }
  }

  pub fn env_usage(
    &mut self,
    name: &str,
    limit: usize,
    root: Option<&str>,
  ) -> Result<EnvUsageResponse> {
    self.refresh_if_stale()?;
    match self.resolve(name, root)? {
      MultiResolve::Unique(meta, session) => {
        let mut resp = session.env_usage(name, limit)?;
        let stamp = self.multi_root(meta);
        attach_root_symbol(&mut resp.symbol, stamp.as_deref());
        for n in &mut resp.readers {
          attach_root(n, stamp.as_deref());
        }
        for n in &mut resp.documented_in {
          attach_root(n, stamp.as_deref());
        }
        Ok(resp)
      }
      MultiResolve::Ambiguous(candidates) => Ok(EnvUsageResponse {
        symbol: ambiguous_symbol(name, candidates),
        origin: None,
        readers: Vec::new(),
        documented_in: Vec::new(),
      }),
      MultiResolve::NotFound => Ok(EnvUsageResponse {
        symbol: not_found_symbol(name),
        origin: None,
        readers: Vec::new(),
        documented_in: Vec::new(),
      }),
    }
  }

  pub fn route_to_data(
    &mut self,
    name: &str,
    depth: usize,
    edge_kinds: Option<Vec<String>>,
    limit: usize,
    root: Option<&str>,
  ) -> Result<RouteToDataResponse> {
    self.refresh_if_stale()?;
    match self.resolve(name, root)? {
      MultiResolve::Unique(meta, session) => {
        let mut resp = session.route_to_data(name, depth, edge_kinds, limit)?;
        let stamp = self.multi_root(meta);
        attach_root_symbol(&mut resp.symbol, stamp.as_deref());
        for n in &mut resp.nodes {
          attach_root(n, stamp.as_deref());
        }
        Ok(resp)
      }
      MultiResolve::Ambiguous(candidates) => {
        let (edge_kind_labels, _) = effective_route_to_data_edge_kinds(edge_kinds);
        Ok(RouteToDataResponse {
          symbol: ambiguous_symbol(name, candidates),
          origin: None,
          depth,
          edge_kinds: edge_kind_labels,
          nodes: Vec::new(),
          edges: Vec::new(),
        })
      }
      MultiResolve::NotFound => {
        let (edge_kind_labels, _) = effective_route_to_data_edge_kinds(edge_kinds);
        Ok(RouteToDataResponse {
          symbol: not_found_symbol(name),
          origin: None,
          depth,
          edge_kinds: edge_kind_labels,
          nodes: Vec::new(),
          edges: Vec::new(),
        })
      }
    }
  }
}

fn attach_root(node: &mut NodeRef, root: Option<&str>) {
  node.root = root.map(str::to_owned);
}

fn attach_root_hole(hole: &mut CoverageHole, root: Option<&str>) {
  hole.root = root.map(str::to_owned);
}

fn attach_root_symbol(symbol: &mut SymbolResponse, root: Option<&str>) {
  for c in &mut symbol.candidates {
    attach_root(c, root);
  }
}

fn not_found_symbol(name: &str) -> SymbolResponse {
  SymbolResponse {
    symbol: name.to_owned(),
    resolved_id: None,
    partial: false,
    candidates: Vec::new(),
  }
}

fn ambiguous_symbol(name: &str, candidates: Vec<NodeRef>) -> SymbolResponse {
  SymbolResponse {
    symbol: name.to_owned(),
    resolved_id: None,
    partial: true,
    candidates,
  }
}

fn empty_stats() -> StatsResponse {
  StatsResponse {
    total_nodes: 0,
    total_edges: 0,
    nodes: HashMap::new(),
    edges: HashMap::new(),
    indexed_at: None,
    index_age_seconds: None,
    graphs: None,
    serve_started_at: None,
    memory_loaded_at: None,
  }
}

fn merge_counts(into: &mut HashMap<String, usize>, from: &HashMap<String, usize>) {
  for (k, v) in from {
    *into.entry(k.clone()).or_default() += *v;
  }
}

fn age_from_indexed_at(indexed_at: Option<i64>) -> (Option<i64>, Option<u64>) {
  match indexed_at {
    Some(ts) if ts >= 0 => {
      let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
      (Some(ts), Some(now.saturating_sub(ts as u64)))
    }
    _ => (None, None),
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::extractor::ExtractResult;
  use crate::graph::Node;
  use crate::store::GraphStore;
  use crate::DEFAULT_LIMIT;
  use ctxspan_config::{default_config_path, Config};
  use std::env;
  use std::path::Path;

  fn unique_tmp(name: &str) -> PathBuf {
    let path = env::temp_dir().join(format!(
      "ctxspan-multi-{name}-{}-{}",
      std::process::id(),
      SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
  }

  fn write_graph(repo: &Path, nodes: Vec<Node>) -> PathBuf {
    let config_path = default_config_path(repo);
    Config::template().write(&config_path).unwrap();
    let config = Config::load(&config_path).unwrap();
    let db = config.graph_db_path(&config_path);
    let mut store = GraphStore::open(&db).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes,
          edges: vec![],
        },
        "test",
      )
      .unwrap();
    config_path
  }

  fn fn_node(id: &str, name: &str) -> Node {
    Node {
      id: id.to_owned(),
      kind: "fn".to_owned(),
      name: Some(name.to_owned()),
      path: Some("src/lib.rs".to_owned()),
    }
  }

  #[test]
  fn find_two_graphs_and_root_filter() {
    let repo_a = unique_tmp("repo-a");
    let repo_b = unique_tmp("repo-b");
    let config_a = write_graph(&repo_a, vec![fn_node("fn:a::ping", "ping")]);
    let config_b = write_graph(&repo_b, vec![fn_node("fn:b::ping", "ping")]);

    let mut graphs = MultiGraph::open(&[config_a, config_b]).unwrap();
    assert_eq!(graphs.len(), 2);

    let found = graphs.find("ping", DEFAULT_LIMIT, None).unwrap();
    assert_eq!(found.matches.len(), 2);
    assert!(found.matches.iter().any(|m| m.id == "fn:a::ping"));
    assert!(found.matches.iter().any(|m| m.id == "fn:b::ping"));
    assert!(found.matches.iter().all(|m| m.root.is_some()));
    let json = serde_json::to_value(&found).unwrap();
    assert!(json["matches"][0].get("root").is_some());

    let only_a = graphs.find("ping", DEFAULT_LIMIT, Some("repo-a")).unwrap();
    assert_eq!(only_a.matches.len(), 1);
    assert_eq!(only_a.matches[0].id, "fn:a::ping");

    let stats = graphs.stats(None).unwrap();
    let graphs_field = stats.graphs.as_ref().expect("graphs array when >1 graph");
    assert_eq!(graphs_field.len(), 2);
    assert_eq!(stats.total_nodes, 2);
    assert!(graphs_field.iter().any(|g| g.root.contains("repo-a")));
    assert!(graphs_field.iter().any(|g| g.root.contains("repo-b")));
    let stats_json = serde_json::to_value(&stats).unwrap();
    assert!(stats_json.get("graphs").is_some());
    assert_eq!(stats_json["total_nodes"], 2);

    let _ = fs::remove_dir_all(&repo_a);
    let _ = fs::remove_dir_all(&repo_b);
  }

  #[test]
  fn single_graph_json_omits_root_and_graphs() {
    let repo = unique_tmp("single");
    let config = write_graph(&repo, vec![fn_node("fn:solo::ping", "ping")]);
    let mut graphs = MultiGraph::open(&[config]).unwrap();

    let found = graphs.find("ping", DEFAULT_LIMIT, None).unwrap();
    assert_eq!(found.matches.len(), 1);
    assert!(found.matches[0].root.is_none());
    let found_json = serde_json::to_value(&found).unwrap();
    assert!(found_json["matches"][0].get("root").is_none());

    let stats = graphs.stats(None).unwrap();
    assert!(stats.graphs.is_none());
    let stats_json = serde_json::to_value(&stats).unwrap();
    assert!(stats_json.get("graphs").is_none());

    let _ = fs::remove_dir_all(&repo);
  }

  #[test]
  fn callers_same_id_in_two_graphs_is_ambiguous() {
    let repo_a = unique_tmp("same-a");
    let repo_b = unique_tmp("same-b");
    let config_a = write_graph(&repo_a, vec![fn_node("fn:demo::ping", "ping")]);
    let config_b = write_graph(&repo_b, vec![fn_node("fn:demo::ping", "ping")]);

    let mut graphs = MultiGraph::open(&[config_a, config_b]).unwrap();
    let callers = graphs.callers("ping", DEFAULT_LIMIT, None).unwrap();
    assert!(callers.symbol.partial);
    assert_eq!(callers.symbol.candidates.len(), 2);
    assert!(callers.callers.is_empty());
    assert!(callers
      .symbol
      .candidates
      .iter()
      .all(|c| c.id == "fn:demo::ping" && c.root.is_some()));

    let filtered = graphs
      .callers("ping", DEFAULT_LIMIT, Some("same-a"))
      .unwrap();
    assert!(!filtered.symbol.partial);
    assert_eq!(
      filtered.symbol.resolved_id.as_deref(),
      Some("fn:demo::ping")
    );

    let _ = fs::remove_dir_all(&repo_a);
    let _ = fs::remove_dir_all(&repo_b);
  }
}
