use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use ctxspan_config::Config;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::graph::Node;
use crate::memory::{
  effective_blast_radius_edge_kinds, effective_edge_kinds, effective_route_to_data_edge_kinds,
};
use crate::query::{
  node_ref, BlastRadiusResponse, BoundariesResponse, CalleesResponse, CallersResponse,
  CoverageHole, CoverageResponse, CoverageSummary, CyclesResponse, EnvUsageResponse, FindResponse,
  GraphStats, HubsResponse, ModulePathResponse, ModulesResponse, NeighborsResponse, NodeRef,
  ReferencesResponse, ResolveResult, RouteToDataResponse, SharedName, SharedResponse, SharedSite,
  StatsResponse, SymbolResponse, BLAST_RADIUS_ADVISORY, CYCLES_MULTI_GRAPH_NOTE, CYCLES_NOTE,
  CYCLES_UNKNOWN_KIND_NOTE, HUBS_MULTI_GRAPH_NOTE, HUBS_NOTE, MODULES_MULTI_GRAPH_NOTE,
  MODULES_NOTE, MODULE_PATH_CHAIN_NOTE, MODULE_PATH_MULTI_GRAPH_NOTE,
};
use crate::session::GraphSession;
use crate::store::GraphStore;

#[derive(Debug, Clone)]
pub struct GraphMeta {
  pub root: PathBuf,
  pub config: PathBuf,
  pub graph_db: PathBuf,
}

pub struct MultiGraph {
  graphs: Vec<(GraphMeta, GraphSession)>,
}

/// Answers older than this are marked `stale`. The graph is not rebuilt for them.
pub const STALE_INDEX_AFTER_SECONDS: u64 = 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexMark {
  pub index_age_seconds: Option<u64>,
  pub stale: bool,
  pub reason: Option<String>,
}

pub fn index_mark(oldest_indexed_at: Option<i64>, saw_graph: bool) -> IndexMark {
  if !saw_graph {
    return IndexMark {
      index_age_seconds: None,
      stale: true,
      reason: Some("no graph is loaded. Run ctxspan index before trusting this answer.".to_owned()),
    };
  }
  let Some(ts) = oldest_indexed_at else {
    return IndexMark {
      index_age_seconds: None,
      stale: true,
      reason: Some(
        "index has no timestamp. Run ctxspan index before trusting this answer.".to_owned(),
      ),
    };
  };
  let (_, age) = age_from_indexed_at(Some(ts));
  let age = age.unwrap_or(0);
  if age > STALE_INDEX_AFTER_SECONDS {
    IndexMark {
      index_age_seconds: Some(age),
      stale: true,
      reason: Some(format!(
        "index is {age}s old, past {STALE_INDEX_AFTER_SECONDS}s. Run ctxspan index before trusting this answer."
      )),
    }
  } else {
    IndexMark {
      index_age_seconds: Some(age),
      stale: false,
      reason: None,
    }
  }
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

  /// Oldest index among the graphs `root` selects. Missing timestamp or age past
  /// `STALE_INDEX_AFTER_SECONDS` is stale.
  pub fn freshness(&mut self, root: Option<&str>) -> Result<IndexMark> {
    self.refresh_if_stale()?;
    let mut oldest: Option<i64> = None;
    let mut saw_graph = false;
    for (_, session) in self.filtered(root) {
      saw_graph = true;
      match session.store().max_indexed_at()? {
        Some(ts) => oldest = Some(oldest.map(|current| current.min(ts)).unwrap_or(ts)),
        None => return Ok(index_mark(None, true)),
      }
    }
    Ok(index_mark(oldest, saw_graph))
  }

  /// JSON of `value`. When the index is stale, adds `stale`, `stale_reason`, and
  /// `index_age_seconds` if that key is not already present.
  pub fn answer_json<T: Serialize>(&mut self, root: Option<&str>, value: &T) -> Result<String> {
    let mark = self.freshness(root)?;
    let mut json = serde_json::to_value(value)?;
    if mark.stale {
      if let Some(obj) = json.as_object_mut() {
        stamp_stale(obj, &mark);
      }
    }
    Ok(serde_json::to_string(&json)?)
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
    let status = if matches.is_empty() {
      "not_found"
    } else if partial {
      "partial"
    } else {
      "ok"
    };
    let next_step = match status {
      "not_found" => Some(
        "Try find with the exact node id or a shorter case-sensitive symbol name; check stats if the index may be stale."
          .to_owned(),
      ),
      "partial" => Some("Use a more specific symbol name, exact node id, or root filter.".to_owned()),
      _ => None,
    };
    Ok(FindResponse {
      query: name.to_owned(),
      status: status.to_owned(),
      partial,
      matches,
      next_step,
    })
  }

  /// Group `topic`, `route`, and `env` nodes that share an id. Databases stay separate.
  pub fn shared(&mut self, name: &str, limit: usize, root: Option<&str>) -> Result<SharedResponse> {
    self.refresh_if_stale()?;
    let mut partial = false;
    let mut dropped_other_kinds = false;
    let mut grouped: std::collections::BTreeMap<String, SharedName> =
      std::collections::BTreeMap::new();

    for (meta, session) in self.filtered(root) {
      let resp = session.find(name, limit)?;
      if resp.partial {
        partial = true;
      }
      let stamp = self.multi_root(meta);
      for node in resp.matches {
        if !matches!(node.kind.as_str(), "topic" | "route" | "env") {
          dropped_other_kinds = true;
          continue;
        }
        let entry = grouped
          .entry(node.id.clone())
          .or_insert_with(|| SharedName {
            id: node.id.clone(),
            kind: node.kind.clone(),
            name: node.name.clone(),
            matched: false,
            sites: Vec::new(),
          });
        entry.sites.push(SharedSite {
          root: stamp.clone(),
          path: node.path,
          line: node.line,
        });
      }
    }

    let mut names: Vec<SharedName> = grouped.into_values().collect();
    for name in &mut names {
      name.sites.sort_by(|a, b| a.root.cmp(&b.root));
      name.matched = name.sites.len() > 1;
    }
    if names.len() > limit {
      partial = true;
      names.truncate(limit);
    }

    Ok(SharedResponse {
      query: name.to_owned(),
      partial,
      names,
      note: dropped_other_kinds
        .then(|| "only topic, route, and env ids are compared across graphs".to_owned()),
    })
  }

  /// IMPORTS that cross a `pkg`, `crate`, or `mod` boundary. Internal imports stay out.
  pub fn boundaries(
    &mut self,
    name: &str,
    limit: usize,
    root: Option<&str>,
  ) -> Result<BoundariesResponse> {
    self.refresh_if_stale()?;
    match self.resolve(name, root)? {
      MultiResolve::Unique(meta, session) => {
        let mut resp = boundaries_of_node(session, name, limit)?;
        let stamp = self.multi_root(meta);
        attach_root_symbol(&mut resp.symbol, stamp.as_deref());
        for node in &mut resp.imported_by {
          attach_root(node, stamp.as_deref());
        }
        for node in &mut resp.imports {
          attach_root(node, stamp.as_deref());
        }
        Ok(resp)
      }
      MultiResolve::Ambiguous(candidates) => {
        Ok(empty_boundaries(ambiguous_symbol(name, candidates), None))
      }
      MultiResolve::NotFound => {
        if let Some(prefix) = name.strip_prefix("crate:") {
          return self.boundaries_for_crate_prefix(name, prefix, limit, root);
        }
        Ok(empty_boundaries(not_found_symbol(name), None))
      }
    }
  }

  fn boundaries_for_crate_prefix(
    &mut self,
    name: &str,
    prefix: &str,
    limit: usize,
    root: Option<&str>,
  ) -> Result<BoundariesResponse> {
    let mut hits = Vec::new();
    for (meta, session) in self.filtered(root) {
      if let Some(resp) = boundaries_for_prefix(session, name, name, prefix, limit)? {
        hits.push((meta.clone(), resp));
      }
    }
    match hits.len() {
      0 => Ok(empty_boundaries(not_found_symbol(name), None)),
      1 => {
        let (meta, mut resp) = hits.pop().expect("one hit");
        let stamp = self.multi_root(&meta);
        attach_root_symbol(&mut resp.symbol, stamp.as_deref());
        for node in &mut resp.imported_by {
          attach_root(node, stamp.as_deref());
        }
        for node in &mut resp.imports {
          attach_root(node, stamp.as_deref());
        }
        Ok(resp)
      }
      _ => {
        let candidates = hits
          .iter()
          .map(|(meta, resp)| {
            let mut node = NodeRef {
              id: resp.origin.clone().unwrap_or_else(|| name.to_owned()),
              kind: "crate".to_owned(),
              name: Some(prefix.to_owned()),
              path: None,
              line: None,
              call_line: None,
              confidence: None,
              fn_role: None,
              root: None,
            };
            attach_root(&mut node, self.multi_root(meta).as_deref());
            node
          })
          .collect();
        Ok(empty_boundaries(ambiguous_symbol(name, candidates), None))
      }
    }
  }

  /// Nodes whose indexed `path` equals `path` (leading `./` ignored).
  pub fn nodes_on_path(
    &mut self,
    path: &str,
    limit: usize,
    root: Option<&str>,
  ) -> Result<Vec<NodeRef>> {
    self.refresh_if_stale()?;
    let path = path.trim().trim_start_matches("./");
    if path.is_empty() || limit == 0 {
      return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for (meta, session) in self.filtered(root) {
      if out.len() >= limit {
        break;
      }
      let found = session.store().nodes_with_paths(&[path.to_owned()])?;
      let stamp = self.multi_root(meta);
      for node in found {
        if out.len() >= limit {
          break;
        }
        let mut nr = node_ref(node);
        attach_root(&mut nr, stamp.as_deref());
        out.push(nr);
      }
    }
    Ok(out)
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
          omitted_by_limit: 0,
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
          omitted_by_limit: 0,
        })
      }
    }
  }

  pub fn cycles(&mut self, kind: &str, limit: usize, root: Option<&str>) -> Result<CyclesResponse> {
    self.refresh_if_stale()?;
    let selected: Vec<_> = self.filtered(root).collect();
    if selected.len() != 1 {
      let note = if selected.len() > 1 {
        CYCLES_MULTI_GRAPH_NOTE
      } else if kind == "CALLS" || kind == "IMPORTS" {
        CYCLES_NOTE
      } else {
        CYCLES_UNKNOWN_KIND_NOTE
      };
      return Ok(CyclesResponse {
        kind: kind.to_owned(),
        cycles: Vec::new(),
        omitted_by_limit: 0,
        note: note.to_owned(),
      });
    }
    selected[0].1.cycles(kind, limit)
  }

  pub fn hubs(&mut self, root: Option<&str>) -> Result<HubsResponse> {
    self.refresh_if_stale()?;
    let selected: Vec<_> = self.filtered(root).collect();
    if selected.len() != 1 {
      let note = if selected.len() > 1 {
        HUBS_MULTI_GRAPH_NOTE
      } else {
        HUBS_NOTE
      };
      return Ok(HubsResponse {
        most_called: Vec::new(),
        calls_most: Vec::new(),
        note: note.to_owned(),
      });
    }
    selected[0].1.hubs()
  }

  pub fn modules(&mut self, limit: usize, root: Option<&str>) -> Result<ModulesResponse> {
    self.refresh_if_stale()?;
    let selected: Vec<_> = self.filtered(root).collect();
    if selected.len() != 1 {
      let note = if selected.len() > 1 {
        MODULES_MULTI_GRAPH_NOTE
      } else {
        MODULES_NOTE
      };
      return Ok(ModulesResponse {
        nodes: Vec::new(),
        edges: Vec::new(),
        omitted_by_limit: 0,
        note: note.to_owned(),
      });
    }
    selected[0].1.modules(limit)
  }

  pub fn module_path(
    &mut self,
    from: &str,
    to: &str,
    root: Option<&str>,
  ) -> Result<ModulePathResponse> {
    self.refresh_if_stale()?;
    let selected: Vec<_> = self.filtered(root).collect();
    if selected.len() != 1 {
      let note = if selected.len() > 1 {
        MODULE_PATH_MULTI_GRAPH_NOTE
      } else {
        MODULE_PATH_CHAIN_NOTE
      };
      return Ok(ModulePathResponse {
        nodes: Vec::new(),
        edges: Vec::new(),
        status: "missing".to_owned(),
        note: note.to_owned(),
      });
    }
    selected[0].1.module_path(from, to)
  }

  pub fn repo_root(&self) -> Option<&std::path::Path> {
    self.graphs.first().map(|(meta, _)| meta.root.as_path())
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
          omitted_by_limit: 0,
          unlinked: None,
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
          omitted_by_limit: 0,
          unlinked: None,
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
          omitted_by_limit: 0,
          unlinked: None,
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
          omitted_by_limit: 0,
          unlinked: None,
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
    status: "not_found".to_owned(),
    resolved_id: None,
    partial: false,
    candidates: Vec::new(),
    next_step: Some(
      "Run find with the exact node id or a shorter case-sensitive symbol name; check stats if the index may be stale."
        .to_owned(),
    ),
  }
}

fn ambiguous_symbol(name: &str, candidates: Vec<NodeRef>) -> SymbolResponse {
  SymbolResponse {
    symbol: name.to_owned(),
    status: "ambiguous".to_owned(),
    resolved_id: None,
    partial: true,
    candidates,
    next_step: Some("Repeat the request with one candidate id or add a root filter.".to_owned()),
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

fn empty_boundaries(symbol: SymbolResponse, note: Option<String>) -> BoundariesResponse {
  BoundariesResponse {
    symbol,
    origin: None,
    imported_by: Vec::new(),
    imports: Vec::new(),
    note,
  }
}

fn boundaries_of_node(
  session: &GraphSession,
  name: &str,
  limit: usize,
) -> Result<BoundariesResponse> {
  let ResolveResult::Unique(id) = session.resolve(name)? else {
    return Ok(empty_boundaries(not_found_symbol(name), None));
  };
  let Some(node) = session.store().get_node(&id)? else {
    return Ok(empty_boundaries(not_found_symbol(name), None));
  };
  let Some(boundary) = boundary_for_node(&node) else {
    return Ok(BoundariesResponse {
      symbol: SymbolResponse {
        symbol: name.to_owned(),
        status: "ok".to_owned(),
        resolved_id: Some(id.clone()),
        partial: false,
        candidates: Vec::new(),
        next_step: Some("Use boundaries with a pkg, crate, or mod node.".to_owned()),
      },
      origin: Some(id),
      imported_by: Vec::new(),
      imports: Vec::new(),
      note: Some("boundaries reads IMPORTS for a pkg, crate, or mod".to_owned()),
    });
  };
  finish_boundary(session, name, &node.id, &boundary, limit)
}

fn boundaries_for_prefix(
  session: &GraphSession,
  query: &str,
  origin: &str,
  prefix: &str,
  limit: usize,
) -> Result<Option<BoundariesResponse>> {
  let boundary = Boundary::Prefix(prefix.to_owned());
  let present = session
    .store()
    .all_nodes()?
    .iter()
    .any(|node| id_inside(&boundary, &node.id));
  if !present {
    return Ok(None);
  }
  Ok(Some(finish_boundary(
    session, query, origin, &boundary, limit,
  )?))
}

fn finish_boundary(
  session: &GraphSession,
  query: &str,
  origin: &str,
  boundary: &Boundary,
  limit: usize,
) -> Result<BoundariesResponse> {
  let (imported_by, imports, truncated) = cross_imports(session.store(), boundary, limit)?;
  Ok(BoundariesResponse {
    symbol: SymbolResponse {
      symbol: query.to_owned(),
      status: "ok".to_owned(),
      resolved_id: Some(origin.to_owned()),
      partial: truncated,
      candidates: Vec::new(),
      next_step: truncated.then(|| "Use a narrower boundary or root filter.".to_owned()),
    },
    origin: Some(origin.to_owned()),
    imported_by,
    imports,
    note: None,
  })
}

enum Boundary {
  Exact(String),
  Prefix(String),
}

fn boundary_for_node(node: &Node) -> Option<Boundary> {
  match node.kind.as_str() {
    "pkg" => Some(Boundary::Exact(node.id.clone())),
    "mod" => node
      .id
      .strip_prefix("mod:")
      .map(|prefix| Boundary::Prefix(prefix.to_owned())),
    "crate" => node
      .id
      .strip_prefix("crate:")
      .map(|prefix| Boundary::Prefix(prefix.to_owned())),
    _ => None,
  }
}

fn id_inside(boundary: &Boundary, id: &str) -> bool {
  match boundary {
    Boundary::Exact(exact) => id == exact,
    Boundary::Prefix(prefix) => qualifier_inside(prefix, id),
  }
}

fn qualifier_inside(prefix: &str, id: &str) -> bool {
  let Some((_, rest)) = id.split_once(':') else {
    return false;
  };
  if rest == prefix
    || rest.starts_with(&format!("{prefix}::"))
    || rest.starts_with(&format!("{prefix}/"))
  {
    return true;
  }
  let file = rest.split('#').next().unwrap_or(rest);
  strip_source_ext(file) == prefix
}

fn strip_source_ext(file: &str) -> &str {
  for ext in [".tsx", ".ts", ".jsx", ".js", ".rs"] {
    if let Some(stem) = file.strip_suffix(ext) {
      return stem;
    }
  }
  file
}

fn cross_imports(
  store: &GraphStore,
  boundary: &Boundary,
  limit: usize,
) -> Result<(Vec<NodeRef>, Vec<NodeRef>, bool)> {
  let mut imported_by = Vec::new();
  let mut imports = Vec::new();
  let mut seen_in = std::collections::HashSet::new();
  let mut seen_out = std::collections::HashSet::new();
  let mut truncated = false;
  for edge in store.edges_of_kind("IMPORTS")? {
    let src_in = id_inside(boundary, &edge.src);
    let dst_in = id_inside(boundary, &edge.dst);
    if src_in == dst_in {
      continue;
    }
    if dst_in {
      if seen_in.insert(edge.src.clone()) {
        if imported_by.len() >= limit {
          truncated = true;
          continue;
        }
        if let Some(node) = store.get_node(&edge.src)? {
          imported_by.push(node_ref(node));
        }
      }
    } else if seen_out.insert(edge.dst.clone()) {
      if imports.len() >= limit {
        truncated = true;
        continue;
      }
      if let Some(node) = store.get_node(&edge.dst)? {
        imports.push(node_ref(node));
      }
    }
  }
  imported_by.sort_by(|a, b| a.id.cmp(&b.id));
  imports.sort_by(|a, b| a.id.cmp(&b.id));
  Ok((imported_by, imports, truncated))
}

fn stamp_stale(obj: &mut Map<String, Value>, mark: &IndexMark) {
  obj.insert("stale".to_owned(), Value::Bool(true));
  if let Some(age) = mark.index_age_seconds {
    obj.entry("index_age_seconds").or_insert(Value::from(age));
  }
  if let Some(reason) = &mark.reason {
    obj.insert("stale_reason".to_owned(), Value::String(reason.clone()));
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
  use crate::graph::{Edge, Node};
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

  fn contract_node(id: &str, kind: &str, name: &str, path: &str) -> Node {
    Node {
      id: id.to_owned(),
      kind: kind.to_owned(),
      name: Some(name.to_owned()),
      path: Some(path.to_owned()),
      line: Some(1),
    }
  }

  fn fn_node(id: &str, name: &str) -> Node {
    Node {
      id: id.to_owned(),
      kind: "fn".to_owned(),
      name: Some(name.to_owned()),
      path: Some("src/lib.rs".to_owned()),
      line: None,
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

  fn write_graph_with_edges(repo: &Path, nodes: Vec<Node>, edges: Vec<Edge>) -> PathBuf {
    let config_path = default_config_path(repo);
    Config::template().write(&config_path).unwrap();
    let config = Config::load(&config_path).unwrap();
    let db = config.graph_db_path(&config_path);
    let mut store = GraphStore::open(&db).unwrap();
    store
      .replace_all(&ExtractResult { nodes, edges }, "test")
      .unwrap();
    config_path
  }

  #[test]
  fn cycles_reads_one_graph() {
    let repo_a = unique_tmp("cyc-a");
    let repo_b = unique_tmp("cyc-b");
    let config_a = write_graph_with_edges(
      &repo_a,
      vec![fn_node("fn:a", "a"), fn_node("fn:b", "b")],
      vec![
        Edge::new("fn:a", "fn:b", "CALLS", 0.9),
        Edge::new("fn:b", "fn:a", "CALLS", 0.9),
      ],
    );
    let config_b = write_graph(&repo_b, vec![fn_node("fn:b::only", "only")]);

    let mut graphs = MultiGraph::open(&[config_a.clone(), config_b]).unwrap();
    let many = graphs.cycles("CALLS", 10, None).unwrap();
    assert!(many.cycles.is_empty());
    assert_eq!(many.omitted_by_limit, 0);
    assert_eq!(many.kind, "CALLS");
    assert_eq!(many.note, CYCLES_MULTI_GRAPH_NOTE);

    let one = graphs.cycles("CALLS", 10, Some("cyc-a")).unwrap();
    assert_eq!(one.note, CYCLES_NOTE);
    assert_eq!(one.cycles.len(), 1);
    let ids: Vec<_> = one.cycles[0]
      .nodes
      .iter()
      .map(|node| node.id.as_str())
      .collect();
    assert_eq!(ids, vec!["fn:a", "fn:b"]);

    let unknown = graphs.cycles("READS", 10, Some("cyc-a")).unwrap();
    assert!(unknown.cycles.is_empty());
    assert_eq!(unknown.omitted_by_limit, 0);
    assert_eq!(unknown.note, CYCLES_UNKNOWN_KIND_NOTE);

    let mut single = MultiGraph::open(&[config_a]).unwrap();
    let alone = single.cycles("CALLS", 10, None).unwrap();
    assert_eq!(alone.cycles.len(), 1);
    assert_eq!(alone.note, CYCLES_NOTE);

    let _ = fs::remove_dir_all(&repo_a);
    let _ = fs::remove_dir_all(&repo_b);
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

  #[test]
  fn index_mark_is_stale_past_the_threshold() {
    let old = index_mark(Some(1), true);
    assert!(old.stale);
    let reason = old.reason.expect("reason");
    assert!(reason.contains("ctxspan index"));
    assert!(!reason.to_lowercase().contains("safe"));

    let now = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap()
      .as_secs() as i64;
    let fresh = index_mark(Some(now), true);
    assert!(!fresh.stale);
    assert!(fresh.reason.is_none());

    let missing = index_mark(None, true);
    assert!(missing.stale);
    assert!(missing.reason.unwrap().contains("no timestamp"));
  }

  #[test]
  fn answer_json_stamps_old_index_and_skips_fresh() {
    let repo = unique_tmp("freshness");
    let config = write_graph(&repo, vec![fn_node("fn:a::ping", "ping")]);
    let loaded = Config::load(&config).unwrap();
    let db = loaded.graph_db_path(&config);
    let mut store = GraphStore::open(&db).unwrap();
    store
      .upsert_file_hashes(&[("src/lib.rs".to_owned(), "abc".to_owned())])
      .unwrap();
    drop(store);

    let mut graphs = MultiGraph::open(&[config]).unwrap();
    let found = graphs.find("ping", DEFAULT_LIMIT, None).unwrap();
    let fresh = graphs.answer_json(None, &found).unwrap();
    assert!(!fresh.contains("\"stale\""));

    let conn = rusqlite::Connection::open(&db).unwrap();
    conn
      .execute("UPDATE file_hashes SET indexed_at = 1", [])
      .unwrap();
    drop(conn);

    let stale = graphs.answer_json(None, &found).unwrap();
    assert!(stale.contains("\"stale\":true"));
    assert!(stale.contains("\"index_age_seconds\""));
    assert!(stale.contains("ctxspan index"));
    assert!(stale.contains("fn:a::ping"));

    let _ = fs::remove_dir_all(&repo);
  }

  #[test]
  fn shared_matches_topic_route_and_env_without_merging() {
    let repo_a = unique_tmp("shared-a");
    let repo_b = unique_tmp("shared-b");
    let config_a = write_graph(
      &repo_a,
      vec![
        contract_node("topic:user.created", "topic", "user.created", "src/a.ts"),
        contract_node(
          "route:POST /api/users",
          "route",
          "POST /api/users",
          "src/a.ts",
        ),
        contract_node("env:JWT_SECRET", "env", "JWT_SECRET", ".env.example"),
        fn_node("fn:a::ping", "ping"),
      ],
    );
    let config_b = write_graph(
      &repo_b,
      vec![
        contract_node("topic:user.created", "topic", "user.created", "src/b.ts"),
        contract_node("env:JWT_SECRET", "env", "JWT_SECRET", "src/b.ts"),
        fn_node("fn:b::ping", "ping"),
      ],
    );
    let mut graphs = MultiGraph::open(&[config_a, config_b]).unwrap();

    let topic = graphs.shared("user.created", DEFAULT_LIMIT, None).unwrap();
    assert_eq!(topic.names.len(), 1);
    assert_eq!(topic.names[0].id, "topic:user.created");
    assert!(topic.names[0].matched);
    assert_eq!(topic.names[0].sites.len(), 2);
    assert!(topic.names[0].sites.iter().all(|s| s.root.is_some()));
    let json = serde_json::to_string(&topic).unwrap();
    assert!(!json.contains("\"edges\""));

    let env = graphs.shared("JWT_SECRET", DEFAULT_LIMIT, None).unwrap();
    assert!(env.names[0].matched);
    assert_eq!(env.names[0].id, "env:JWT_SECRET");

    let route = graphs
      .shared("POST /api/users", DEFAULT_LIMIT, None)
      .unwrap();
    assert!(!route.names[0].matched);
    assert_eq!(route.names[0].sites.len(), 1);

    let only_b = graphs
      .shared("user.created", DEFAULT_LIMIT, Some("shared-b"))
      .unwrap();
    assert_eq!(only_b.names[0].sites.len(), 1);
    assert!(!only_b.names[0].matched);

    let fns = graphs.shared("ping", DEFAULT_LIMIT, None).unwrap();
    assert!(fns.names.is_empty());
    assert!(fns.note.unwrap().contains("topic, route, and env"));

    let _ = fs::remove_dir_all(&repo_a);
    let _ = fs::remove_dir_all(&repo_b);
  }

  #[test]
  fn boundaries_keeps_cross_package_imports() {
    let repo = unique_tmp("boundaries");
    let config_path = default_config_path(&repo);
    Config::template().write(&config_path).unwrap();
    let config = Config::load(&config_path).unwrap();
    let db = config.graph_db_path(&config_path);
    let mut store = GraphStore::open(&db).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            contract_node("pkg:pg", "pkg", "pg", "package.json"),
            contract_node("mod:api", "mod", "api", "api/src/lib.rs"),
            contract_node("fn:api::handler", "fn", "handler", "api/src/lib.rs"),
            contract_node("mod:web", "mod", "web", "web/src/lib.rs"),
            contract_node("mod:web::page", "mod", "page", "web/src/page.rs"),
          ],
          edges: vec![
            Edge::new("mod:api", "pkg:pg", "IMPORTS", 0.9),
            Edge::new("mod:api", "fn:api::handler", "IMPORTS", 0.9),
            Edge::new("mod:api", "mod:web::page", "IMPORTS", 0.9),
            Edge::new("mod:web", "fn:api::handler", "IMPORTS", 0.9),
          ],
        },
        "test",
      )
      .unwrap();
    drop(store);

    let mut graphs = MultiGraph::open(&[config_path]).unwrap();
    let pkg = graphs.boundaries("pg", DEFAULT_LIMIT, None).unwrap();
    assert_eq!(pkg.origin.as_deref(), Some("pkg:pg"));
    assert_eq!(pkg.imported_by.len(), 1);
    assert_eq!(pkg.imported_by[0].id, "mod:api");
    assert!(pkg.imports.is_empty());

    let crate_api = graphs.boundaries("crate:api", DEFAULT_LIMIT, None).unwrap();
    assert_eq!(crate_api.origin.as_deref(), Some("crate:api"));
    assert!(crate_api.imported_by.iter().any(|n| n.id == "mod:web"));
    assert!(crate_api.imports.iter().any(|n| n.id == "pkg:pg"));
    assert!(crate_api.imports.iter().any(|n| n.id == "mod:web::page"));
    assert!(!crate_api.imports.iter().any(|n| n.id == "fn:api::handler"));
    assert!(!crate_api.imported_by.iter().any(|n| n.id == "mod:api"));

    let _ = fs::remove_dir_all(&repo);
  }
}
