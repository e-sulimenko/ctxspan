use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use ctxspan_config::workspace::{LinkKind, WorkspaceConfig};
use ctxspan_config::Config;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::graph::Node;
use crate::impact::{
  build_checklist, next_step, severity_for, sort_targets, CrossLinkRef, ImpactFile, ImpactQuery,
  ImpactResponse, ImpactSeverity, ImpactSummary, ImpactTarget, ImpactUnlinked, WorkspaceImpactInfo,
  WorkspaceRepoView, DEFAULT_CHECKLIST_LIMIT, IMPACT_ADVISORY, IMPACT_SCHEMA, MAX_IMPACT_LIMIT,
};
use crate::memory::{
  effective_blast_radius_edge_kinds, effective_edge_kinds, effective_path_kinds,
  effective_route_to_data_edge_kinds, PathDirection,
};
use crate::query::{
  node_ref, BlastRadiusResponse, BoundariesResponse, CalleesResponse, CallersResponse,
  CoverageHole, CoverageResponse, CoverageSummary, CyclesResponse, EnvUsageResponse, FindMode,
  FindResponse, GraphStats, HubsResponse, ModulePathResponse, ModulesResponse, NeighborsResponse,
  NodeRef, PathResponse, ReferencesResponse, ResolveResult, RouteToDataResponse, SharedName,
  SharedResponse, SharedSite, StatsResponse, SymbolResponse, BLAST_RADIUS_ADVISORY,
  CYCLES_MULTI_GRAPH_NOTE, CYCLES_NOTE, CYCLES_UNKNOWN_KIND_NOTE, HUBS_MULTI_GRAPH_NOTE, HUBS_NOTE,
  MODULES_MULTI_GRAPH_NOTE, MODULES_NOTE, MODULE_PATH_CHAIN_NOTE, MODULE_PATH_MULTI_GRAPH_NOTE,
  PATH_MULTI_GRAPH_NOTE,
};
use crate::session::GraphSession;
use crate::store::GraphStore;
use crate::workspace::{
  CrossLink, LinkEndpoint, LinkIndex, LinkStatus, RepoStamp, WorkspaceArtifact,
  MAX_CROSS_LINK_HOPS, MAX_CROSS_STARTS, MAX_LINKS_PER_NODE, MAX_LINKS_TOTAL,
};

#[derive(Debug, Clone)]
pub struct GraphMeta {
  pub root: PathBuf,
  pub config: PathBuf,
  pub graph_db: PathBuf,
}

pub struct MultiGraph {
  graphs: Vec<(GraphMeta, GraphSession)>,
  workspace: Option<WorkspaceRuntime>,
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
    // `--config` takes a ctxspan.yaml. Handing it a graph.db is the common
    // mix-up; the DB belongs to the repo it sits in.
    if config_path
      .file_name()
      .and_then(|name| name.to_str())
      .is_some_and(|name| name.ends_with(".db"))
    {
      let repo = config_path
        .parent()
        .and_then(|ctxspan_dir| ctxspan_dir.parent())
        .map(|root| root.display().to_string())
        .unwrap_or_else(|| config_path.display().to_string());
      bail!(
        "`--config` expects a ctxspan.yaml, not a graph database ({}); run the command from the repo root ({}), or omit `--config` to use the walk-up `.ctxspan/`",
        config_path.display(),
        repo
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
    Ok(Self {
      graphs,
      workspace: None,
    })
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
    self.resolve_preferring(name, root, None)
  }

  fn resolve_route(&self, name: &str, root: Option<&str>) -> Result<MultiResolve<'_>> {
    self.resolve_preferring(name, root, Some(&["route", "gql"]))
  }

  fn resolve_preferring(
    &self,
    name: &str,
    root: Option<&str>,
    preferred_kinds: Option<&[&str]>,
  ) -> Result<MultiResolve<'_>> {
    let mut uniques: Vec<(&GraphMeta, &GraphSession, String)> = Vec::new();
    let mut extra: Vec<NodeRef> = Vec::new();

    for (meta, session) in self.filtered(root) {
      match session.resolve(name)? {
        ResolveResult::Unique(id) => uniques.push((meta, session, id)),
        ResolveResult::Ambiguous(mut nodes) => {
          if let Some(kinds) = preferred_kinds {
            let filtered: Vec<Node> = nodes
              .iter()
              .filter(|n| kinds.contains(&n.kind.as_str()))
              .cloned()
              .collect();
            if filtered.len() == 1 {
              uniques.push((meta, session, filtered[0].id.clone()));
              continue;
            }
            if !filtered.is_empty() {
              nodes = filtered;
            }
          }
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
    self.find_with_mode(name, limit, root, FindMode::Auto)
  }

  pub fn find_with_mode(
    &mut self,
    name: &str,
    limit: usize,
    root: Option<&str>,
    mode: FindMode,
  ) -> Result<FindResponse> {
    self.refresh_if_stale()?;
    let mut matches = Vec::new();
    let mut partial = false;
    let mut matched_by = "none";
    let mut total = 0usize;
    for (meta, session) in self.filtered(root) {
      if matches.len() >= limit {
        partial = true;
        break;
      }
      let remaining = limit - matches.len();
      let resp = session.find_with_mode(name, remaining, mode)?;
      total += resp.total;
      if resp.partial {
        partial = true;
      }
      if resp.matched_by == "exact" {
        matched_by = "exact";
      } else if matched_by == "none" || matched_by == "contains" {
        matched_by = "contains";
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
    let next_step = match (status, matched_by) {
      ("not_found", _) => Some(
        "Try find with the exact node id, a shorter case-sensitive symbol name, or contains mode; check stats if the index may be stale."
          .to_owned(),
      ),
      (_, "contains") => Some(
        "These are substring matches. Use one of the returned ids, or pass exact mode to narrow the search."
          .to_owned(),
      ),
      ("partial", _) => Some("Use a more specific symbol name, exact node id, or root filter.".to_owned()),
      _ => None,
    };
    Ok(FindResponse {
      query: name.to_owned(),
      status: status.to_owned(),
      matched_by: matched_by.to_owned(),
      partial,
      total,
      omitted: total.saturating_sub(matches.len()),
      matches,
      next_step,
    })
  }

  /// Additive: node refs of the allowed `kinds`, ordered by id and capped at
  /// `limit`. The page uses it for discovery lists (`pkg:`/`crate:`/`mod:`,
  /// `route:`/`gql:`) so the user does not have to type an exact id.
  pub fn nodes_of_kinds(
    &mut self,
    kinds: &[String],
    limit: usize,
    root: Option<&str>,
  ) -> Result<Vec<NodeRef>> {
    if kinds.is_empty() || limit == 0 {
      return Ok(Vec::new());
    }
    self.refresh_if_stale()?;
    let refs: Vec<&str> = kinds.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for (meta, session) in self.filtered(root) {
      let stamp = self.multi_root(meta);
      for mut node in session
        .store()
        .nodes_of_kinds(&refs)?
        .into_iter()
        .map(node_ref)
      {
        attach_root(&mut node, stamp.as_deref());
        out.push(node);
        if out.len() >= limit {
          break;
        }
      }
      if out.len() >= limit {
        break;
      }
    }
    out.truncate(limit);
    Ok(out)
  }

  /// Group `topic`, `route`, and `env` nodes that share an id. Databases stay separate.
  pub fn shared(&mut self, name: &str, limit: usize, root: Option<&str>) -> Result<SharedResponse> {
    self.refresh_if_stale()?;
    let mut partial = false;
    let mut dropped_other_kinds = false;
    let mut grouped: std::collections::BTreeMap<String, SharedName> =
      std::collections::BTreeMap::new();

    for (meta, session) in self.filtered(root) {
      let resp = session.find_with_mode(name, limit, FindMode::Exact)?;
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
    offset: usize,
    root: Option<&str>,
  ) -> Result<BoundariesResponse> {
    self.refresh_if_stale()?;
    match self.resolve(name, root)? {
      MultiResolve::Unique(meta, session) => {
        let mut resp = boundaries_of_node(session, name, limit, offset)?;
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
          return self.boundaries_for_crate_prefix(name, prefix, limit, offset, root);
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
    offset: usize,
    root: Option<&str>,
  ) -> Result<BoundariesResponse> {
    let mut hits = Vec::new();
    for (meta, session) in self.filtered(root) {
      if let Some(resp) = boundaries_for_prefix(session, name, name, prefix, limit, offset)? {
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

  pub fn explain(
    &mut self,
    name: &str,
    limit: usize,
    root: Option<&str>,
  ) -> Result<crate::explain::ExplainResponse> {
    self.refresh_if_stale()?;
    match self.resolve(name, root)? {
      MultiResolve::Unique(meta, session) => {
        let mut resp = session.explain(name, limit)?;
        let stamp = self.multi_root(meta);
        attach_root_symbol(&mut resp.symbol, stamp.as_deref());
        if let Some(node) = &mut resp.node {
          attach_root(node, stamp.as_deref());
        }
        Ok(resp)
      }
      MultiResolve::Ambiguous(candidates) => Ok(crate::explain::empty_explain(ambiguous_symbol(
        name, candidates,
      ))),
      MultiResolve::NotFound => Ok(crate::explain::empty_explain(not_found_symbol(name))),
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
        last_index: None,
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
      last_index: None,
    })
  }

  pub fn coverage(&mut self, limit: usize, root: Option<&str>) -> Result<CoverageResponse> {
    self.coverage_with_test_policy(limit, root, false)
  }

  pub fn coverage_with_test_policy(
    &mut self,
    limit: usize,
    root: Option<&str>,
    include_tests: bool,
  ) -> Result<CoverageResponse> {
    self.refresh_if_stale()?;
    let mut summary = CoverageSummary::default();
    let mut holes = Vec::new();
    for (meta, session) in self.filtered(root) {
      let resp = if include_tests {
        session.coverage_including_tests(limit)?
      } else {
        session.coverage(limit)?
      };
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

  pub fn shortest_path(
    &mut self,
    from: &str,
    to: &str,
    edge_kinds: Option<Vec<String>>,
    direction: PathDirection,
    max_hops: usize,
    root: Option<&str>,
  ) -> Result<PathResponse> {
    self.refresh_if_stale()?;
    let selected: Vec<_> = self.filtered(root).collect();
    if selected.len() != 1 {
      let (edge_kinds, _) = effective_path_kinds(edge_kinds);
      return Ok(PathResponse {
        from: from.to_owned(),
        to: to.to_owned(),
        status: "not_found".to_owned(),
        reason: Some("missing_node".to_owned()),
        hops: 0,
        direction: direction.as_str().to_owned(),
        max_hops,
        edge_kinds,
        nodes: Vec::new(),
        edges: Vec::new(),
        from_id: None,
        to_id: None,
        searched_nodes: 0,
        partial: false,
        note: PATH_MULTI_GRAPH_NOTE.to_owned(),
        next_step: Some("Pass one --config or a root that selects one graph.".to_owned()),
      });
    }
    selected[0]
      .1
      .shortest_path(from, to, edge_kinds, direction, max_hops)
  }

  pub fn repo_root(&self) -> Option<&std::path::Path> {
    self.graphs.first().map(|(meta, _)| meta.root.as_path())
  }

  /// Absolute roots of the graphs the `root` filter selects.
  /// Empty when the filter matches no loaded graph; all roots when `root` is `None`.
  pub fn selected_roots(&self, root: Option<&str>) -> Vec<String> {
    self
      .filtered(root)
      .map(|(meta, _)| Self::root_display(meta))
      .collect()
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
    match self.resolve_route(name, root)? {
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
          unlinked_kind: None,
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
          unlinked_kind: None,
        })
      }
    }
  }

  /// Change → possibly affected nodes across every loaded graph.
  ///
  /// Each graph resolves the same paths on its own; `root` stamps are attached
  /// when more than one graph is loaded. Graphs are not merged: the same id in
  /// two graphs is two different nodes, deduped by `(root, id)`.
  pub fn impact(&mut self, query: &ImpactQuery, root: Option<&str>) -> Result<ImpactResponse> {
    self.refresh_if_stale()?;
    let selected: Vec<(&GraphMeta, ImpactResponse)> = self
      .filtered(root)
      .map(|(meta, session)| session.impact(query).map(|response| (meta, response)))
      .collect::<Result<Vec<_>>>()?;

    if selected.len() == 1 && !self.is_multi() {
      return Ok(selected.into_iter().next().unwrap().1);
    }

    let mut merged = ImpactResponse {
      query: query.clone(),
      changed: Vec::new(),
      affected: Vec::new(),
      checklist: Vec::new(),
      files: Vec::new(),
      unmatched_files: Vec::new(),
      excluded_test_files: Vec::new(),
      ambiguous_repo_files: Vec::new(),
      unlinked: Vec::new(),
      summary: ImpactSummary::default(),
      advisory: IMPACT_ADVISORY.to_owned(),
      next_step: None,
      schema: IMPACT_SCHEMA.to_owned(),
      workspace: None,
    };
    let mut seen_changed: HashSet<(String, String)> = HashSet::new();
    let mut seen_affected: HashSet<(String, String)> = HashSet::new();
    let mut matched_inputs: HashSet<String> = HashSet::new();

    for (meta, mut response) in selected {
      let stamp = self.multi_root(meta);
      for node in &mut response.changed {
        attach_root(node, stamp.as_deref());
      }
      for target in &mut response.affected {
        attach_root(&mut target.node, stamp.as_deref());
      }
      for file in &mut response.files {
        file.root = stamp.clone();
        if file.path.is_some() {
          matched_inputs.insert(file.input.clone());
        }
      }
      for file in &response.excluded_test_files {
        if !merged.excluded_test_files.contains(file) {
          merged.excluded_test_files.push(file.clone());
        }
      }
      for mut item in response.unlinked {
        item.root = stamp.clone();
        merged.unlinked.push(item);
      }
      merged.summary.add(&response.summary);
      for node in response.changed {
        let key = (node.root.clone().unwrap_or_default(), node.id.clone());
        if seen_changed.insert(key) {
          merged.changed.push(node);
        }
      }
      for target in response.affected {
        let key = (
          target.node.root.clone().unwrap_or_default(),
          target.node.id.clone(),
        );
        if seen_affected.insert(key) {
          merged.affected.push(target);
        }
      }
      merged.files.extend(response.files);
    }

    let mut seen_inputs: HashSet<&str> = HashSet::new();
    for input in &query.files {
      if seen_inputs.insert(input.as_str()) && !matched_inputs.contains(input) {
        merged.unmatched_files.push(input.clone());
      }
    }

    // One page, not one page per graph.
    sort_targets(&mut merged.affected);
    merged.summary.omitted_by_limit = merged
      .summary
      .omitted_by_limit
      .saturating_add(merged.affected.len().saturating_sub(query.limit));
    if merged.affected.len() > query.limit {
      merged.affected.truncate(query.limit);
      merged.summary.partial = true;
    }

    // `summary.files*` counts inputs, not per-graph resolutions of them.
    merged.summary.files = seen_inputs.len();
    merged.summary.files_matched = merged
      .files
      .iter()
      .filter(|file| file.path.is_some())
      .map(|file| file.input.as_str())
      .collect::<HashSet<&str>>()
      .len();
    merged.summary.files_unmatched = merged.summary.files - merged.summary.files_matched;
    merged.summary.changed_nodes = merged.changed.len();
    merged.summary.seeds = merged.changed.len();
    // The page was truncated above: recount every page-derived signal from what
    // is left, otherwise `summary` describes the pre-cap per-graph pages.
    merged.summary.recount_targets(&merged.affected);
    merged.checklist = build_checklist(&merged.affected, DEFAULT_CHECKLIST_LIMIT);
    merged.summary.partial |= !merged.unmatched_files.is_empty();

    merged.next_step = if !merged.unmatched_files.is_empty() && self.is_multi() {
      Some(
        "Some paths matched no graph. Pass root (or check --config) to say which repository the path belongs to."
          .to_owned(),
      )
    } else {
      next_step(
        &merged.query,
        &merged.files,
        &merged.unmatched_files,
        &merged.excluded_test_files,
        &merged.affected,
        merged.changed.is_empty(),
        merged.summary.omitted_by_limit,
        false,
        false,
      )
    };

    Ok(merged)
  }
}

// ---------------------------------------------------------------------------
// Workspace / cross-repo links
// ---------------------------------------------------------------------------

/// Cross-repo request options. `repo` chooses the seed repository; `cross_repo`
/// is `false` for `--no-cross-repo` (links loaded, not traversed).
#[derive(Debug, Clone)]
pub struct WorkspaceQuery {
  pub repo: Option<String>,
  pub cross_repo: bool,
  pub refresh: bool,
}

impl Default for WorkspaceQuery {
  fn default() -> Self {
    Self {
      repo: None,
      cross_repo: true,
      refresh: true,
    }
  }
}

pub struct WorkspaceRuntime {
  pub config: WorkspaceConfig,
  pub config_path: PathBuf,
  pub artifact: Option<WorkspaceArtifact>,
  pub status: LinkStatus,
  pub reason: Option<String>,
}

struct CrossStart {
  root: String,
  id: String,
  distance: usize,
  via: Vec<String>,
  via_kinds: Vec<String>,
  confidence: Option<f32>,
  is_seed: bool,
  relation: Option<String>,
  cross_hops: usize,
  via_links: Vec<CrossLinkRef>,
}

fn cross_continuable(kind: &str) -> bool {
  link_node_kind(kind) || matches!(kind, "fn" | "method" | "component" | "hook" | "class")
}

/// Continue the cross BFS from a just-reported target when it can itself carry
/// a link or reach one through its own effects (`fn` publishing another topic).
/// The edge that reached it is kept so a topic reached through `PUBLISHES` may
/// cross to consumers (and cycles are then cut by `visited`); endpoint hops have
/// no relation and stop there.
fn cross_continuation(target: &ImpactTarget, start: &CrossStart) -> Option<CrossStart> {
  if !cross_continuable(&target.node.kind) {
    return None;
  }
  let root = target.node.root.clone()?;
  Some(CrossStart {
    root,
    id: target.node.id.clone(),
    distance: target.distance,
    via: target.via.clone(),
    via_kinds: target.via_kinds.clone(),
    confidence: target.confidence,
    is_seed: false,
    relation: target.relation.clone(),
    cross_hops: start.cross_hops + 1,
    via_links: target.via_links.clone(),
  })
}

/// A changed/affected file that imports a workspace package reaches the
/// provider repo even though `pkg` nodes are local noise (no `path`, not in the
/// effect plan): the package link's importer endpoint carries `importer_paths`,
/// so the start is derived from the file, not from a graph node.
fn package_importer_starts(index: &LinkIndex, merged: &ImpactResponse) -> Vec<CrossStart> {
  let mut starts = Vec::new();
  let mut seen: HashSet<(String, String)> = HashSet::new();
  for link in index
    .links
    .iter()
    .filter(|link| link.kind == LinkKind::Package)
  {
    for endpoint in link
      .endpoints
      .iter()
      .filter(|endpoint| endpoint.roles.iter().any(|role| role == "importer"))
    {
      if endpoint.importer_paths.is_empty() {
        continue;
      }
      let Some(pkg_node) = endpoint.node.clone() else {
        continue;
      };
      if !seen.insert((endpoint.root.clone(), pkg_node.clone())) {
        continue;
      }
      let matches = |path: Option<&str>| {
        path.is_some_and(|path| path_matches_importer(path, &endpoint.importer_paths))
      };
      let mut start = None;
      for node in &merged.changed {
        if node.root.as_deref() == Some(endpoint.root.as_str()) && matches(node.path.as_deref()) {
          start = Some(CrossStart {
            root: endpoint.root.clone(),
            id: pkg_node.clone(),
            distance: 0,
            via: vec![node.id.clone()],
            via_kinds: Vec::new(),
            confidence: None,
            is_seed: true,
            relation: Some("IMPORTS".to_owned()),
            cross_hops: 0,
            via_links: Vec::new(),
          });
          break;
        }
      }
      if start.is_none() {
        for target in merged.affected.iter().filter(|target| !target.cross_repo) {
          if target.node.root.as_deref() != Some(endpoint.root.as_str())
            || !matches(target.node.path.as_deref())
          {
            continue;
          }
          let mut via = target.via.clone();
          via.push(target.node.id.clone());
          start = Some(CrossStart {
            root: endpoint.root.clone(),
            id: pkg_node.clone(),
            distance: target.distance,
            via,
            via_kinds: target.via_kinds.clone(),
            confidence: target.confidence,
            is_seed: true,
            relation: Some("IMPORTS".to_owned()),
            cross_hops: 0,
            via_links: target.via_links.clone(),
          });
          break;
        }
      }
      if let Some(start) = start {
        starts.push(start);
      }
    }
  }
  starts
}

fn path_matches_importer(path: &str, patterns: &[String]) -> bool {
  patterns.iter().any(|pattern| {
    path == pattern
      || pattern.ends_with(&format!("/{path}"))
      || path.ends_with(&format!("/{pattern}"))
  })
}

fn link_node_kind(kind: &str) -> bool {
  matches!(
    kind,
    "topic"
      | "queue"
      | "exchange"
      | "env"
      | "table"
      | "collection"
      | "ch_table"
      | "route"
      | "http_call"
      | "pkg"
  )
}

fn min_confidence(values: &[Option<f32>]) -> Option<f32> {
  values
    .iter()
    .flatten()
    .copied()
    .reduce(|left, right| left.min(right))
}

fn workspace_repo_name(config: &WorkspaceConfig, root: &str) -> Option<String> {
  config
    .repos
    .iter()
    .find(|repo| repo.root.display().to_string() == root)
    .map(|repo| repo.name.clone())
}

fn cross_link_ref(
  link: &CrossLink,
  from_root: &str,
  to_root: &str,
  config: &WorkspaceConfig,
) -> CrossLinkRef {
  CrossLinkRef {
    kind: link.kind.as_str().to_owned(),
    id: link.id.clone(),
    confidence: link.confidence,
    from_root: from_root.to_owned(),
    to_root: to_root.to_owned(),
    from_repo: workspace_repo_name(config, from_root),
    to_repo: workspace_repo_name(config, to_root),
  }
}

fn cross_direction_allowed(link: &CrossLink, start: &CrossStart, peer: &LinkEndpoint) -> bool {
  match link.direction.as_str() {
    "from_to" => {
      if let (Some(from), Some(to)) = (&link.from_root, &link.to_root) {
        if &start.root != from || &peer.root != to {
          return false;
        }
      }
    }
    "to_from" => {
      if let (Some(from), Some(to)) = (&link.from_root, &link.to_root) {
        if &start.root != to || &peer.root != from {
          return false;
        }
      }
    }
    _ => {}
  }
  match link.kind {
    LinkKind::Topic => {
      if start.is_seed {
        true
      } else {
        start.relation.as_deref() == Some("PUBLISHES")
      }
    }
    LinkKind::Http => {
      if link.has_role(&start.root, "server") {
        link.has_role(&peer.root, "client")
      } else {
        link.has_role(&peer.root, "server")
      }
    }
    LinkKind::Queue | LinkKind::Exchange | LinkKind::Rabbit => {
      link.has_role(&start.root, "producer") && link.has_role(&peer.root, "consumer")
    }
    LinkKind::Package => {
      link.has_role(&start.root, "importer") && link.has_role(&peer.root, "provider")
    }
    // A client document reaches the server field that implements it and back;
    // two servers that reuse an operation name still share the contract.
    LinkKind::Gql => {
      if link.has_role(&start.root, "client") {
        link.has_role(&peer.root, "server")
      } else if link.has_role(&start.root, "server") {
        link.has_role(&peer.root, "client") || link.has_role(&peer.root, "server")
      } else {
        true
      }
    }
    LinkKind::Env | LinkKind::Data | LinkKind::Route => true,
  }
}

fn better_remote(existing: &ImpactTarget, candidate: &ImpactTarget) -> bool {
  match candidate.distance.cmp(&existing.distance) {
    std::cmp::Ordering::Less => true,
    std::cmp::Ordering::Greater => false,
    std::cmp::Ordering::Equal => {
      candidate.confidence.unwrap_or(0.0) > existing.confidence.unwrap_or(0.0)
    }
  }
}

impl MultiGraph {
  /// Resolve a workspace yaml and build one `GraphMeta` per repo. Use
  /// `MultiGraph::open_metas` after this and `attach_workspace`.
  pub fn open_workspace(
    cwd: &std::path::Path,
    path: &std::path::Path,
  ) -> Result<(Vec<GraphMeta>, WorkspaceConfig, PathBuf)> {
    let mut config_path = if path.is_absolute() {
      path.to_path_buf()
    } else {
      cwd.join(path)
    };
    if config_path.is_dir() {
      config_path = config_path.join(ctxspan_config::workspace::WORKSPACE_FILE);
    }
    if !config_path.is_file() {
      bail!(
        "workspace config not found at {}; run `ctxspan workspace init --repo name=path`",
        config_path.display()
      );
    }
    let config = WorkspaceConfig::load(&config_path)?;
    let config_path = fs::canonicalize(&config_path).unwrap_or(config_path);
    let mut metas = Vec::new();
    for repo in &config.repos {
      let (config_file, graph_db) = match &repo.config {
        Some(path) => (path.clone(), ctxspan_config::graph_db_path(path)),
        None => {
          let candidate = ctxspan_config::default_config_path(&repo.root);
          if candidate.is_file() {
            (candidate.clone(), ctxspan_config::graph_db_path(&candidate))
          } else {
            let home = Config::ensure_home_yaml(&ctxspan_config::home_ctxspan_dir(), false)?;
            (home, ctxspan_config::repo_graph_db(&repo.root))
          }
        }
      };
      if !graph_db.is_file() {
        bail!(
          "workspace repo `{}`: graph database not found at {}; run `ctxspan index` in {}",
          repo.name,
          graph_db.display(),
          repo.root.display()
        );
      }
      metas.push(GraphMeta {
        root: repo.root.clone(),
        config: config_file,
        graph_db,
      });
    }
    Ok((metas, config, config_path))
  }

  pub fn attach_workspace(&mut self, config: WorkspaceConfig, config_path: PathBuf) -> Result<()> {
    config.validate_roots()?;
    for repo in &config.repos {
      if !self.graphs.iter().any(|(meta, _)| meta.root == repo.root) {
        bail!(
          "workspace repo `{}` ({}) is not loaded; start serve/impact with the workspace",
          repo.name,
          repo.root.display()
        );
      }
    }
    self.workspace = Some(WorkspaceRuntime {
      config,
      config_path,
      artifact: None,
      status: LinkStatus::Missing,
      reason: None,
    });
    Ok(())
  }

  pub fn workspace(&self) -> Option<&WorkspaceRuntime> {
    self.workspace.as_ref()
  }

  fn current_stamps(&self) -> Result<Vec<RepoStamp>> {
    let runtime = self
      .workspace
      .as_ref()
      .context("workspace is not attached")?;
    let mut out = Vec::new();
    for (meta, session) in &self.graphs {
      let Some(repo) = runtime
        .config
        .repos
        .iter()
        .find(|repo| repo.root == meta.root)
      else {
        continue;
      };
      out.push(crate::workspace::repo_stamp(
        &repo.name,
        &meta.root,
        Some(&meta.config),
        &meta.graph_db,
        repo.package.as_deref(),
        session.store(),
      )?);
    }
    Ok(out)
  }

  fn build_artifact_now(&mut self, write: bool) -> Result<WorkspaceArtifact> {
    let runtime = self
      .workspace
      .as_ref()
      .context("workspace is not attached")?;
    let config = runtime.config.clone();
    let config_path = runtime.config_path.clone();
    let artifact_path = config.artifact.clone();

    let mut sets = Vec::new();
    let mut stamps = Vec::new();
    for (meta, session) in &self.graphs {
      let Some(repo) = config.repos.iter().find(|repo| repo.root == meta.root) else {
        continue;
      };
      let root = meta.root.display().to_string();
      sets.push(crate::workspace::candidate_set(
        &repo.name,
        &root,
        repo.package.as_deref(),
        session.store(),
      )?);
      stamps.push(crate::workspace::repo_stamp(
        &repo.name,
        &meta.root,
        Some(&meta.config),
        &meta.graph_db,
        repo.package.as_deref(),
        session.store(),
      )?);
    }

    let artifact = crate::workspace::build_artifact(
      &config,
      &config_path,
      &sets,
      stamps,
      crate::workspace::now_seconds(),
    )?;
    if write {
      artifact.write(&artifact_path)?;
    }
    if let Some(runtime) = &mut self.workspace {
      runtime.artifact = Some(artifact.clone());
      runtime.status = LinkStatus::Fresh;
      runtime.reason = None;
    }
    Ok(artifact)
  }

  /// Always rebuild and (by default) write `.ctxspan/workspace.json`.
  pub fn workspace_link(&mut self) -> Result<WorkspaceArtifact> {
    self.refresh_if_stale()?;
    self.build_artifact_now(true)
  }

  /// Rebuild in memory for `workspace link --no-write`.
  pub fn workspace_link_preview(&mut self) -> Result<WorkspaceArtifact> {
    self.refresh_if_stale()?;
    self.build_artifact_now(false)
  }

  /// Fresh artifact from disk when possible; otherwise live-resolve in memory
  /// (`refresh = true`) or return what is on disk with an honest status. The
  /// last element is `true` only when the returned artifact really came from
  /// disk, so callers never label a live rebuild as `artifact`.
  pub fn workspace_artifact(
    &mut self,
    refresh: bool,
  ) -> Result<(WorkspaceArtifact, LinkStatus, Option<String>, bool)> {
    self.refresh_if_stale()?;
    let runtime = self
      .workspace
      .as_ref()
      .context("workspace is not attached")?;
    let config = runtime.config.clone();
    let config_path = runtime.config_path.clone();
    let artifact_path = config.artifact.clone();
    let current = self.current_stamps()?;
    let check = crate::workspace::check_artifact(&artifact_path, &config, &config_path, &current)?;
    if check.status.is_fresh() {
      if let Some(artifact) = check.artifact {
        if let Some(runtime) = &mut self.workspace {
          runtime.artifact = Some(artifact.clone());
          runtime.status = LinkStatus::Fresh;
          runtime.reason = None;
        }
        return Ok((artifact, LinkStatus::Fresh, None, true));
      }
    }
    if refresh || check.artifact.is_none() {
      let artifact = self.build_artifact_now(false)?;
      return Ok((artifact, check.status, check.reason, false));
    }
    if let Some(runtime) = &mut self.workspace {
      runtime.status = check.status;
      runtime.reason = check.reason.clone();
    }
    Ok((
      check.artifact.expect("checked above"),
      check.status,
      check.reason,
      true,
    ))
  }

  pub fn workspace_repos(&self) -> Result<Vec<RepoStamp>> {
    self.current_stamps()
  }

  fn session_by_root(&self, root: &str) -> Option<&GraphSession> {
    self
      .graphs
      .iter()
      .find(|(meta, _)| Self::root_display(meta) == root)
      .map(|(_, session)| session)
  }

  fn graph_index_for_repo(&self, repo: &str) -> Option<usize> {
    let runtime = self.workspace.as_ref()?;
    let wanted = runtime.config.repo(repo)?;
    self
      .graphs
      .iter()
      .position(|(meta, _)| meta.root == wanted.root)
  }

  /// Workspace impact: local walk, then BFS over the link artifact. `root`
  /// still narrows the graph(s) used for seeds, as in single-graph impact.
  pub fn impact_workspace(
    &mut self,
    query: &ImpactQuery,
    root: Option<&str>,
    options: &WorkspaceQuery,
  ) -> Result<ImpactResponse> {
    self.refresh_if_stale()?;
    let (artifact, status, status_reason, used_artifact) =
      self.workspace_artifact(options.refresh)?;
    let config = self
      .workspace
      .as_ref()
      .context("workspace is not attached")?
      .config
      .clone();

    let selected: Vec<usize> = if let Some(repo) = &options.repo {
      let index = self.graph_index_for_repo(repo).ok_or_else(|| {
        anyhow::anyhow!(
          "workspace repo `{repo}` not found; `ctxspan workspace list` shows the names"
        )
      })?;
      if let Some(filter) = root {
        if !Self::root_matches(&self.graphs[index].0, filter) {
          bail!("--repo `{repo}` does not match root `{filter}`");
        }
      }
      vec![index]
    } else {
      self
        .graphs
        .iter()
        .enumerate()
        .filter(|(_, (meta, _))| match root {
          None => true,
          Some(filter) => Self::root_matches(meta, filter),
        })
        .map(|(index, _)| index)
        .collect()
    };
    if selected.is_empty() {
      bail!(
        "root `{}` matches no loaded graph",
        root.unwrap_or_default()
      );
    }

    // The local pass is not paginated: cross-phase needs every candidate, and
    // the final page is truncated once across local + cross targets.
    let mut local_query = query.clone();
    local_query.limit = MAX_IMPACT_LIMIT;

    // First pass: ambiguity between repos is visible in `files[].path`.
    let mut first: Vec<(usize, ImpactResponse)> = Vec::new();
    for &index in &selected {
      first.push((index, self.graphs[index].1.impact(&local_query)?));
    }
    let mut ambiguous: Vec<String> = Vec::new();
    if selected.len() > 1 && options.repo.is_none() {
      let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
      for (_, response) in &first {
        for file in &response.files {
          if file.path.is_some() {
            *counts.entry(file.input.clone()).or_default() += 1;
          }
        }
      }
      ambiguous = counts
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|(input, _)| input)
        .collect();
    }
    let responses: Vec<(usize, ImpactResponse)> = if ambiguous.is_empty() {
      first
    } else {
      let mut filtered = local_query.clone();
      filtered.files.retain(|file| !ambiguous.contains(file));
      let mut out = Vec::new();
      for &index in &selected {
        out.push((index, self.graphs[index].1.impact(&filtered)?));
      }
      out
    };

    let is_multi = self.is_multi();
    let mut merged = ImpactResponse {
      query: query.clone(),
      changed: Vec::new(),
      affected: Vec::new(),
      checklist: Vec::new(),
      files: Vec::new(),
      unmatched_files: Vec::new(),
      excluded_test_files: Vec::new(),
      ambiguous_repo_files: ambiguous.clone(),
      unlinked: Vec::new(),
      summary: ImpactSummary::default(),
      advisory: IMPACT_ADVISORY.to_owned(),
      next_step: None,
      schema: IMPACT_SCHEMA.to_owned(),
      workspace: None,
    };
    let mut seen_changed: HashSet<(String, String)> = HashSet::new();
    let mut seen_affected: HashSet<(String, String)> = HashSet::new();
    let mut matched_inputs: HashSet<String> = HashSet::new();
    let mut local_roots: Vec<String> = Vec::new();

    for (index, mut response) in responses {
      let stamp = if is_multi {
        Some(Self::root_display(&self.graphs[index].0))
      } else {
        None
      };
      if let Some(stamp) = &stamp {
        if !local_roots.contains(stamp) {
          local_roots.push(stamp.clone());
        }
      }
      for node in &mut response.changed {
        attach_root(node, stamp.as_deref());
      }
      for target in &mut response.affected {
        attach_root(&mut target.node, stamp.as_deref());
      }
      for file in &mut response.files {
        file.root = stamp.clone();
        if file.path.is_some() {
          matched_inputs.insert(file.input.clone());
        }
      }
      for file in &response.excluded_test_files {
        if !merged.excluded_test_files.contains(file) {
          merged.excluded_test_files.push(file.clone());
        }
      }
      for mut item in response.unlinked {
        item.root = stamp.clone();
        merged.unlinked.push(item);
      }
      merged.summary.add(&response.summary);
      for node in response.changed {
        let key = (node.root.clone().unwrap_or_default(), node.id.clone());
        if seen_changed.insert(key) {
          merged.changed.push(node);
        }
      }
      for target in response.affected {
        let key = (
          target.node.root.clone().unwrap_or_default(),
          target.node.id.clone(),
        );
        if seen_affected.insert(key) {
          merged.affected.push(target);
        }
      }
      merged.files.extend(response.files);
    }

    for input in &ambiguous {
      merged.files.push(ImpactFile {
        input: input.clone(),
        path: None,
        matched_by: "ambiguous_repo".to_owned(),
        nodes: 0,
        root: None,
      });
    }
    merged.files.sort_by(|a, b| {
      query
        .files
        .iter()
        .position(|input| input == &a.input)
        .unwrap_or(usize::MAX)
        .cmp(
          &query
            .files
            .iter()
            .position(|input| input == &b.input)
            .unwrap_or(usize::MAX),
        )
    });
    merged.files.dedup_by(|a, b| a.input == b.input);
    let mut seen_inputs: HashSet<&str> = HashSet::new();
    for input in &query.files {
      if seen_inputs.insert(input.as_str()) && !matched_inputs.contains(input) {
        merged.unmatched_files.push(input.clone());
      }
    }

    // --- cross-repo phase --------------------------------------------------
    let index = artifact.link_index();
    let mut links_used: HashSet<usize> = HashSet::new();
    let mut cycles_cut = 0usize;
    let mut cross_partial = false;
    let mut cross_omitted = 0usize;
    let mut cross_starts = 0usize;
    let mut cross_targets: std::collections::BTreeMap<(String, String), ImpactTarget> =
      std::collections::BTreeMap::new();

    if options.cross_repo && !index.is_empty() {
      let mut visited: HashMap<(String, String), usize> = HashMap::new();
      for node in &merged.changed {
        if let Some(root) = &node.root {
          visited.insert((root.clone(), node.id.clone()), 0);
        }
      }
      for target in &merged.affected {
        if let Some(root) = &target.node.root {
          visited
            .entry((root.clone(), target.node.id.clone()))
            .or_insert(target.distance);
        }
      }
      let mut queue: std::collections::VecDeque<CrossStart> = std::collections::VecDeque::new();
      for node in &merged.changed {
        if let Some(root) = &node.root {
          queue.push_back(CrossStart {
            root: root.clone(),
            id: node.id.clone(),
            distance: 0,
            via: Vec::new(),
            via_kinds: Vec::new(),
            confidence: None,
            is_seed: true,
            relation: None,
            cross_hops: 0,
            via_links: Vec::new(),
          });
        }
      }
      let mut starts: Vec<CrossStart> = merged
        .affected
        .iter()
        .filter(|target| !target.cross_repo)
        .filter(|target| link_node_kind(&target.node.kind))
        .filter_map(|target| {
          let root = target.node.root.clone()?;
          Some(CrossStart {
            root,
            id: target.node.id.clone(),
            distance: target.distance,
            via: target.via.clone(),
            via_kinds: target.via_kinds.clone(),
            confidence: target.confidence,
            is_seed: false,
            relation: target.relation.clone(),
            cross_hops: 0,
            via_links: target.via_links.clone(),
          })
        })
        .collect();
      starts.extend(package_importer_starts(&index, &merged));
      starts.sort_by(|a, b| {
        (a.distance, a.root.as_str(), a.id.as_str()).cmp(&(
          b.distance,
          b.root.as_str(),
          b.id.as_str(),
        ))
      });
      queue.extend(starts);

      while let Some(start) = queue.pop_front() {
        if start.cross_hops > MAX_CROSS_LINK_HOPS {
          cross_partial = true;
          continue;
        }
        let all_indexes: Vec<usize> = {
          let mut seen = HashSet::new();
          let mut out = Vec::new();
          for (link_index, link) in index.links.iter().enumerate() {
            if link.endpoints.iter().any(|endpoint| {
              endpoint.root == start.root
                && (endpoint.node.as_deref() == Some(start.id.as_str())
                  || link.id == start.id
                  || endpoint
                    .sites
                    .iter()
                    .any(|site| site.id.as_deref() == Some(start.id.as_str())))
            }) {
              if seen.insert(link_index) {
                out.push(link_index);
              }
            }
          }
          out
        };
        for link_index in all_indexes.into_iter().take(MAX_LINKS_PER_NODE) {
          if links_used.len() >= MAX_LINKS_TOTAL {
            cross_partial = true;
            break;
          }
          let link = &index.links[link_index];
          for peer in &link.endpoints {
            if peer.root == start.root {
              continue;
            }
            if !cross_direction_allowed(link, &start, peer) {
              continue;
            }
            let peer_node_id = peer.node.clone().unwrap_or_else(|| link.id.clone());
            let new_distance = start.distance + 1;
            if let Some(existing) = visited.get(&(peer.root.clone(), peer_node_id.clone())) {
              if *existing <= new_distance {
                cycles_cut += 1;
                continue;
              }
            }
            visited.insert((peer.root.clone(), peer_node_id.clone()), new_distance);
            links_used.insert(link_index);
            let link_ref = cross_link_ref(link, &start.root, &peer.root, &config);
            let via = {
              let mut via = start.via.clone();
              via.push(start.id.clone());
              via
            };

            // Package is a repo-level signal: no provider files are expanded.
            if link.kind == LinkKind::Package {
              let target = ImpactTarget {
                node: NodeRef {
                  id: format!("repo:{}", peer.repo),
                  kind: "repo".to_owned(),
                  name: Some(peer.repo.clone()),
                  path: None,
                  line: None,
                  call_line: None,
                  confidence: None,
                  fn_role: None,
                  root: Some(peer.root.clone()),
                },
                distance: new_distance,
                via: via.clone(),
                via_kinds: {
                  let mut kinds = start.via_kinds.clone();
                  kinds.push("LINK:package".to_owned());
                  kinds
                },
                relation: Some("IMPORTS".to_owned()),
                severity: ImpactSeverity::Low,
                confidence: min_confidence(&[start.confidence, Some(link.confidence)]),
                direction: "dependent".to_owned(),
                root: Some(peer.root.clone()),
                cross_repo: true,
                link_kind: Some(link.kind.as_str().to_owned()),
                link_confidence: Some(link.confidence),
                via_links: {
                  let mut refs = start.via_links.clone();
                  refs.push(link_ref.clone());
                  refs
                },
              };
              let continuation = cross_continuation(&target, &start);
              match cross_targets.get(&(peer.root.clone(), target.node.id.clone())) {
                Some(existing) if !better_remote(existing, &target) => {}
                _ => {
                  cross_targets.insert((peer.root.clone(), target.node.id.clone()), target);
                  if let Some(next) = continuation {
                    queue.push_back(next);
                  }
                }
              }
              continue;
            }

            let Some(session) = self.session_by_root(&peer.root) else {
              continue;
            };
            let Some(peer_node) = session.store().get_node(&peer_node_id)? else {
              continue;
            };

            // Client → server is terminal: report the server route, do not
            // expand its handler in the server repo.
            let client_to_server =
              link.kind == LinkKind::Http && link.has_role(&start.root, "client");
            let peer_is_endpoint = match link.kind {
              LinkKind::Http | LinkKind::Rabbit | LinkKind::Route => true,
              _ => false,
            };
            if peer_is_endpoint || client_to_server {
              let confidence = min_confidence(&[start.confidence, Some(link.confidence)]);
              let via_kinds = {
                let mut kinds = start.via_kinds.clone();
                kinds.push(format!("LINK:{}", link.kind));
                kinds
              };
              let severity = severity_for(
                new_distance,
                &peer_node.kind,
                "dependent",
                None,
                confidence,
                &via_kinds,
                peer_node.path.as_deref(),
              );
              let target = ImpactTarget {
                node: {
                  let mut nr = node_ref(peer_node.clone());
                  nr.root = Some(peer.root.clone());
                  nr
                },
                distance: new_distance,
                via: via.clone(),
                via_kinds,
                relation: None,
                severity,
                confidence,
                direction: "dependent".to_owned(),
                root: Some(peer.root.clone()),
                cross_repo: true,
                link_kind: Some(link.kind.as_str().to_owned()),
                link_confidence: Some(link.confidence),
                via_links: {
                  let mut refs = start.via_links.clone();
                  refs.push(link_ref.clone());
                  refs
                },
              };
              let continuation = cross_continuation(&target, &start);
              match cross_targets.get(&(peer.root.clone(), target.node.id.clone())) {
                Some(existing) if !better_remote(existing, &target) => {}
                _ => {
                  cross_targets.insert((peer.root.clone(), target.node.id.clone()), target);
                  if let Some(next) = continuation {
                    queue.push_back(next);
                  }
                }
              }
            }
            if client_to_server {
              continue;
            }
            if link.kind == LinkKind::Http && !link.has_role(&start.root, "server") {
              continue;
            }
            if cross_starts >= MAX_CROSS_STARTS {
              cross_partial = true;
              cross_omitted += 1;
              continue;
            }
            cross_starts += 1;
            let walk = session.impact_from_seeds(&local_query, std::slice::from_ref(&peer_node))?;
            cross_partial |= walk.partial;
            cross_omitted += walk.omitted;
            for hit in walk.targets {
              let mut via_kinds = start.via_kinds.clone();
              via_kinds.push(format!("LINK:{}", link.kind));
              via_kinds.extend(hit.via_kinds.iter().cloned());
              let mut hit_via = start.via.clone();
              hit_via.push(start.id.clone());
              hit_via.extend(hit.via.iter().cloned());
              let confidence =
                min_confidence(&[start.confidence, Some(link.confidence), hit.confidence]);
              let severity = severity_for(
                new_distance + hit.distance,
                &hit.node.kind,
                "dependent",
                hit.relation.as_deref(),
                confidence,
                &via_kinds,
                hit.node.path.as_deref(),
              );
              let target = ImpactTarget {
                node: {
                  let mut nr = hit.node;
                  nr.root = Some(peer.root.clone());
                  nr
                },
                distance: new_distance + hit.distance,
                via: hit_via,
                via_kinds,
                relation: hit.relation,
                severity,
                confidence,
                direction: "dependent".to_owned(),
                root: Some(peer.root.clone()),
                cross_repo: true,
                link_kind: Some(link.kind.as_str().to_owned()),
                link_confidence: Some(link.confidence),
                via_links: {
                  let mut refs = start.via_links.clone();
                  refs.push(link_ref.clone());
                  refs
                },
              };
              let key = (peer.root.clone(), target.node.id.clone());
              let continuation = cross_continuation(&target, &start);
              match cross_targets.get(&key) {
                Some(existing) if !better_remote(existing, &target) => {}
                _ => {
                  cross_targets.insert(key, target);
                  if let Some(next) = continuation {
                    queue.push_back(next);
                  }
                }
              }
            }
          }
        }
      }
    }

    for ((root, id), target) in cross_targets {
      let key = (root, id);
      if merged.affected.iter().any(|existing| {
        existing.node.root.as_deref() == Some(key.0.as_str()) && existing.node.id == key.1
      }) {
        continue;
      }
      merged.affected.push(target);
    }

    // Workspace-specific unlinked notes.
    for seed in &merged.changed {
      if !link_node_kind(&seed.kind) {
        continue;
      }
      let root = seed.root.as_deref().unwrap_or_default();
      let has_peer = index
        .links_for(root, &seed.id)
        .any(|link| link.endpoints.iter().any(|endpoint| endpoint.root != root));
      if has_peer {
        continue;
      }
      if merged
        .unlinked
        .iter()
        .any(|item| item.id == seed.id && item.root.as_deref() == seed.root.as_deref())
      {
        continue;
      }
      let (reason_kind, reason) = if seed.kind == "http_call" {
        (
          "link_no_counterpart",
          "no server route for this http_call in any workspace repo; an explicit http link may be needed"
            .to_owned(),
        )
      } else {
        (
          "link_no_peer",
          "no workspace link matches this node; cross-repo impact may be missing".to_owned(),
        )
      };
      merged.unlinked.push(ImpactUnlinked {
        id: seed.id.clone(),
        kind: seed.kind.clone(),
        reason_kind: reason_kind.to_owned(),
        reason,
        root: seed.root.clone(),
      });
    }
    for ignored in &artifact.ignored {
      if ignored.kind == LinkKind::Package && ignored.reason == "no_provider" {
        merged.unlinked.push(ImpactUnlinked {
          id: ignored.id.clone(),
          kind: "pkg".to_owned(),
          reason_kind: "link_no_provider".to_owned(),
          reason: "package is not declared as repos[].package by any workspace repo".to_owned(),
          root: None,
        });
      }
    }

    // One page across local + cross targets.
    sort_targets(&mut merged.affected);
    merged.summary.omitted_by_limit = merged
      .summary
      .omitted_by_limit
      .saturating_add(merged.affected.len().saturating_sub(query.limit))
      .saturating_add(cross_omitted);
    if merged.affected.len() > query.limit {
      merged.affected.truncate(query.limit);
      merged.summary.partial = true;
    }
    merged.summary.files = seen_inputs.len();
    merged
      .files
      .retain(|file| seen_inputs.contains(file.input.as_str()));
    merged.summary.files_matched = merged
      .files
      .iter()
      .filter(|file| file.path.is_some())
      .map(|file| file.input.as_str())
      .collect::<HashSet<&str>>()
      .len();
    merged.summary.files_unmatched = merged.summary.files - merged.summary.files_matched;
    merged.summary.changed_nodes = merged.changed.len();
    merged.summary.seeds = merged.changed.len();
    merged.summary.recount_targets(&merged.affected);
    merged.summary.partial |= cross_partial || !ambiguous.is_empty() || !status.is_fresh();
    merged.checklist = build_checklist(&merged.affected, DEFAULT_CHECKLIST_LIMIT);
    merged.advisory = format!(
      "{IMPACT_ADVISORY} Cross-repo targets come from static workspace links (ids, not runtime traffic). A missing link is not proof that no other service is affected. Links may be stale after a reindex."
    );

    let repo_views = artifact
      .repos
      .iter()
      .map(|stamp| WorkspaceRepoView {
        name: stamp.name.clone(),
        root: stamp.root.clone(),
        indexed_at: stamp.indexed_at,
        commit: stamp.commit.clone(),
        stale: status != LinkStatus::Fresh && status != LinkStatus::Missing,
      })
      .collect();
    let cross_on_page = merged
      .affected
      .iter()
      .filter(|target| target.cross_repo)
      .count();
    let mut warnings: Vec<String> = artifact
      .warnings
      .iter()
      .map(|warning| format!("{} {}: {}", warning.kind, warning.id, warning.reason))
      .collect();
    if !used_artifact && !status.is_fresh() {
      warnings.push(format!(
        "workspace links rebuilt live ({}); the on-disk artifact was not used",
        status_reason
          .clone()
          .unwrap_or_else(|| status.as_str().to_owned())
      ));
    }
    let source = if used_artifact { "artifact" } else { "live" };
    merged.workspace = Some(WorkspaceImpactInfo {
      config: self
        .workspace
        .as_ref()
        .map(|runtime| runtime.config_path.display().to_string())
        .unwrap_or_default(),
      artifact: self
        .workspace
        .as_ref()
        .map(|runtime| runtime.config.artifact.display().to_string()),
      source: source.to_owned(),
      links_built_at: Some(artifact.generated_at),
      links_age_seconds: artifact.link_age_seconds(),
      links_available: artifact.links.len(),
      links_used: links_used.len(),
      cross_repo_targets: cross_on_page,
      repos: repo_views,
      stale: !status.is_fresh(),
      stale_reason: status_reason.clone(),
      warnings,
      cycles_cut,
      partial: cross_partial || !ambiguous.is_empty() || !status.is_fresh(),
      repo: options.repo.clone(),
      cross_repo: options.cross_repo,
    });

    let next_step = if !status.is_fresh() {
      Some(
        "Workspace links may be stale. Run `ctxspan workspace link` after `ctxspan index`."
          .to_owned(),
      )
    } else if !ambiguous.is_empty() {
      Some(format!(
        "A changed path matches more than one workspace repo; pass --repo <name> (one of: {}).",
        config
          .repos
          .iter()
          .map(|repo| repo.name.as_str())
          .collect::<Vec<_>>()
          .join(", ")
      ))
    } else if cross_on_page == 0 && options.cross_repo {
      Some(
        "No workspace link matched these targets; inspect `ctxspan workspace list --json` or add an explicit link."
          .to_owned(),
      )
    } else {
      next_step(
        &merged.query,
        &merged.files,
        &merged.unmatched_files,
        &merged.excluded_test_files,
        &merged.affected,
        merged.changed.is_empty(),
        merged.summary.omitted_by_limit,
        false,
        false,
      )
    };
    merged.next_step = next_step;

    Ok(merged)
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
    last_index: None,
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
    imported_by_total: 0,
    imports: Vec::new(),
    imports_total: 0,
    offset: 0,
    note,
  }
}

fn boundaries_of_node(
  session: &GraphSession,
  name: &str,
  limit: usize,
  offset: usize,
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
      imported_by_total: 0,
      imports: Vec::new(),
      imports_total: 0,
      offset: 0,
      note: Some("boundaries reads IMPORTS for a pkg, crate, or mod".to_owned()),
    });
  };
  finish_boundary(session, name, &node.id, &boundary, limit, offset)
}

fn boundaries_for_prefix(
  session: &GraphSession,
  query: &str,
  origin: &str,
  prefix: &str,
  limit: usize,
  offset: usize,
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
    session, query, origin, &boundary, limit, offset,
  )?))
}

fn finish_boundary(
  session: &GraphSession,
  query: &str,
  origin: &str,
  boundary: &Boundary,
  limit: usize,
  offset: usize,
) -> Result<BoundariesResponse> {
  let (imported_by, imports, imported_by_total, imports_total) =
    cross_imports(session.store(), boundary, limit, offset)?;
  let more_in = imported_by_total > offset + imported_by.len();
  let more_out = imports_total > offset + imports.len();
  let truncated = more_in || more_out;
  Ok(BoundariesResponse {
    symbol: SymbolResponse {
      symbol: query.to_owned(),
      status: "ok".to_owned(),
      resolved_id: Some(origin.to_owned()),
      partial: truncated,
      candidates: Vec::new(),
      next_step: truncated.then(|| {
        format!(
          "More than {limit} entries: repeat with offset={} to see the next page.",
          offset + limit
        )
      }),
    },
    origin: Some(origin.to_owned()),
    imported_by,
    imported_by_total,
    imports,
    imports_total,
    offset,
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
  offset: usize,
) -> Result<(Vec<NodeRef>, Vec<NodeRef>, usize, usize)> {
  let mut imported_by_ids = std::collections::BTreeSet::new();
  let mut import_ids = std::collections::BTreeSet::new();
  for edge in store.edges_of_kind("IMPORTS")? {
    let src_in = id_inside(boundary, &edge.src);
    let dst_in = id_inside(boundary, &edge.dst);
    if src_in == dst_in {
      continue;
    }
    if dst_in {
      imported_by_ids.insert(edge.src.clone());
    } else {
      import_ids.insert(edge.dst.clone());
    }
  }
  // Pages are sliced from the sorted id sets, so `offset` is stable between calls.
  let imported_by = page(store, &imported_by_ids, limit, offset)?;
  let imports = page(store, &import_ids, limit, offset)?;
  Ok((
    imported_by,
    imports,
    imported_by_ids.len(),
    import_ids.len(),
  ))
}

fn page(
  store: &GraphStore,
  ids: &std::collections::BTreeSet<String>,
  limit: usize,
  offset: usize,
) -> Result<Vec<NodeRef>> {
  let mut out = Vec::new();
  for id in ids.iter().skip(offset).take(limit) {
    if let Some(node) = store.get_node(id)? {
      out.push(node_ref(node));
    }
  }
  Ok(out)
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
  use crate::impact::ImpactSeverity;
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
  fn path_multi_graph_without_root() {
    let repo_a = unique_tmp("path-a");
    let repo_b = unique_tmp("path-b");
    let config_a = write_graph(&repo_a, vec![fn_node("fn:a::ping", "ping")]);
    let config_b = write_graph(&repo_b, vec![fn_node("fn:b::ping", "ping")]);
    let mut graphs = MultiGraph::open(&[config_a, config_b]).unwrap();

    let response = graphs
      .shortest_path(
        "fn:a::ping",
        "fn:b::ping",
        None,
        PathDirection::Out,
        8,
        None,
      )
      .unwrap();
    assert_eq!(response.status, "not_found");
    assert_eq!(response.note, PATH_MULTI_GRAPH_NOTE);
    assert!(response.nodes.is_empty());

    let _ = fs::remove_dir_all(&repo_a);
    let _ = fs::remove_dir_all(&repo_b);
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
  fn selected_roots_respects_filter() {
    let repo_a = unique_tmp("roots-a");
    let repo_b = unique_tmp("roots-b");
    let config_a = write_graph(&repo_a, vec![fn_node("fn:a::ping", "ping")]);
    let config_b = write_graph(&repo_b, vec![fn_node("fn:b::ping", "ping")]);
    let graphs = MultiGraph::open(&[config_a, config_b]).unwrap();

    assert_eq!(graphs.selected_roots(None).len(), 2);
    let only_a = graphs.selected_roots(Some("roots-a"));
    assert_eq!(only_a.len(), 1);
    assert!(only_a[0].contains("roots-a"));
    assert!(graphs.selected_roots(Some("no-such-repo")).is_empty());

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
    let pkg = graphs.boundaries("pg", DEFAULT_LIMIT, 0, None).unwrap();
    assert_eq!(pkg.origin.as_deref(), Some("pkg:pg"));
    assert_eq!(pkg.imported_by.len(), 1);
    assert_eq!(pkg.imported_by_total, 1);
    assert_eq!(pkg.imported_by[0].id, "mod:api");
    assert!(pkg.imports.is_empty());
    assert_eq!(pkg.imports_total, 0);

    // The `limit` cap is reported through the totals: `crate:api` imports two
    // outside nodes (`pkg:pg`, `mod:web::page`), only one is listed.
    let capped = graphs.boundaries("crate:api", 1, 0, None).unwrap();
    assert!(capped.symbol.partial);
    assert_eq!(capped.imports_total, 2);
    assert_eq!(capped.imports.len(), 1);
    assert_eq!(capped.offset, 0);
    assert!(capped
      .symbol
      .next_step
      .as_deref()
      .unwrap_or_default()
      .contains("offset=1"));

    // `offset` pages from the same sorted id set; the last page is not partial.
    let second = graphs.boundaries("crate:api", 1, 1, None).unwrap();
    assert_eq!(second.offset, 1);
    assert_eq!(second.imports_total, 2);
    assert_eq!(second.imports.len(), 1);
    assert_ne!(second.imports[0].id, capped.imports[0].id);
    assert!(!second.symbol.partial);
    assert!(second.symbol.next_step.is_none());

    let crate_api = graphs
      .boundaries("crate:api", DEFAULT_LIMIT, 0, None)
      .unwrap();
    assert_eq!(crate_api.origin.as_deref(), Some("crate:api"));
    assert_eq!(crate_api.imported_by_total, 1);
    assert_eq!(crate_api.imports_total, 2);
    assert!(!crate_api.symbol.partial);
    assert!(crate_api.imported_by.iter().any(|n| n.id == "mod:web"));
    assert!(crate_api.imports.iter().any(|n| n.id == "pkg:pg"));
    assert!(crate_api.imports.iter().any(|n| n.id == "mod:web::page"));
    assert!(!crate_api.imports.iter().any(|n| n.id == "fn:api::handler"));
    assert!(!crate_api.imported_by.iter().any(|n| n.id == "mod:api"));

    let _ = fs::remove_dir_all(&repo);
  }

  #[test]
  fn route_to_data_prefers_route_over_inline_fn() {
    let repo = unique_tmp("route-prefer");
    let config = write_graph_with_edges(
      &repo,
      vec![
        contract_node("route:PATCH /:id", "route", "PATCH /:id", "src/routes/x.ts"),
        contract_node(
          "fn:src/routes/x.ts#PATCH /:id",
          "fn",
          "PATCH /:id",
          "src/routes/x.ts",
        ),
      ],
      vec![Edge::new(
        "route:PATCH /:id",
        "fn:src/routes/x.ts#PATCH /:id",
        "HANDLES",
        0.9,
      )],
    );

    let mut graphs = MultiGraph::open(&[config]).unwrap();
    let resp = graphs
      .route_to_data("PATCH /:id", 2, None, DEFAULT_LIMIT, None)
      .unwrap();
    assert_eq!(resp.symbol.resolved_id.as_deref(), Some("route:PATCH /:id"));
    assert_ne!(resp.symbol.status, "ambiguous");
    assert!(resp
      .nodes
      .iter()
      .any(|n| n.id == "fn:src/routes/x.ts#PATCH /:id"));

    let _ = fs::remove_dir_all(&repo);
  }

  #[test]
  fn multi_graph_impact_splits_by_root() {
    let repo_a = unique_tmp("impact-a");
    let repo_b = unique_tmp("impact-b");
    let nodes = || {
      vec![
        contract_node("fn:src/users.ts#save", "fn", "save", "src/users.ts"),
        contract_node(
          "column:public.users.user_id",
          "column",
          "user_id",
          "migrations/001_users.sql",
        ),
      ]
    };
    let edges = || {
      vec![Edge::new(
        "fn:src/users.ts#save",
        "column:public.users.user_id",
        "WRITES",
        0.9,
      )]
    };
    let config_a = write_graph_with_edges(&repo_a, nodes(), edges());
    let config_b = write_graph_with_edges(&repo_b, nodes(), edges());

    let mut graphs = MultiGraph::open(&[config_a, config_b]).unwrap();
    let query = ImpactQuery::new(vec!["src/users.ts".to_owned()]);
    let resp = graphs.impact(&query, None).unwrap();

    // Same relative path and same ids, two repositories: two seeds, two targets.
    assert_eq!(resp.changed.len(), 2);
    assert!(resp.changed.iter().all(|node| node.root.is_some()));
    assert_eq!(resp.unmatched_files, Vec::<String>::new());
    // `summary.files*` counts one input, not one resolution per graph.
    assert_eq!(resp.summary.files, 1);
    assert_eq!(resp.summary.files_matched, 1);
    assert_eq!(resp.affected.len(), 2);
    assert!(resp.affected.iter().all(|item| item.node.root.is_some()));
    let roots: std::collections::HashSet<&str> = resp
      .affected
      .iter()
      .filter_map(|item| item.node.root.as_deref())
      .collect();
    assert_eq!(roots.len(), 2);
    assert_eq!(resp.summary.tables, 0);
    assert_eq!(resp.summary.columns, 2);
    assert_eq!(resp.summary.severity_counts.critical, 2);
    assert_eq!(resp.summary.worst_severity, Some(ImpactSeverity::Critical));
    assert_eq!(resp.checklist.len(), 2);
    assert_eq!(resp.checklist[0].rank, 1);
    assert!(resp.checklist.iter().all(|item| item.node.root.is_some()));

    // One page, not one page per graph.
    let mut capped = query.clone();
    capped.limit = 1;
    let capped = graphs.impact(&capped, None).unwrap();
    assert_eq!(capped.affected.len(), 1);
    assert_eq!(capped.summary.affected_nodes, 1);
    assert_eq!(capped.summary.omitted_by_limit, 1);
    assert!(capped.summary.partial);
    // Counters describe the returned page, not the pre-cap per-graph pages.
    assert_eq!(capped.summary.columns, 1);
    assert_eq!(capped.summary.tables, 0);
    assert_eq!(capped.summary.routes, 0);
    let kind_total = capped.summary.routes
      + capped.summary.gql
      + capped.summary.tables
      + capped.summary.columns
      + capped.summary.collections
      + capped.summary.ch_tables
      + capped.summary.ch_columns
      + capped.summary.env
      + capped.summary.topics
      + capped.summary.queues
      + capped.summary.exchanges
      + capped.summary.components
      + capped.summary.hooks
      + capped.summary.functions
      + capped.summary.other;
    assert_eq!(kind_total, capped.summary.affected_nodes);
    assert_eq!(kind_total, capped.affected.len());
    // `next_step` must quote the merged omitted count, not one graph's.
    let step = capped.next_step.as_deref().unwrap_or_default();
    assert!(
      step.contains(&format!(
        "{} node(s) omitted",
        capped.summary.omitted_by_limit
      )),
      "{step}"
    );

    // `unlinked` is per graph and carries its root.
    let mut unlinked_query = query.clone();
    unlinked_query.files = vec!["src/orphan.ts".to_owned()];
    let orphan_nodes = || {
      vec![
        contract_node("fn:src/users.ts#save", "fn", "save", "src/users.ts"),
        contract_node("fn:src/orphan.ts#orphan", "fn", "orphan", "src/orphan.ts"),
      ]
    };
    let repo_c = unique_tmp("impact-c");
    let repo_d = unique_tmp("impact-d");
    let config_c = write_graph(&repo_c, orphan_nodes());
    let config_d = write_graph(&repo_d, orphan_nodes());
    let mut orphans = MultiGraph::open(&[config_c, config_d]).unwrap();
    let orphan = orphans.impact(&unlinked_query, None).unwrap();
    assert_eq!(orphan.unlinked.len(), 2);
    assert!(orphan.unlinked.iter().all(|item| item.root.is_some()));
    let _ = fs::remove_dir_all(&repo_c);
    let _ = fs::remove_dir_all(&repo_d);

    let only_a = graphs.impact(&query, Some("impact-a")).unwrap();
    assert_eq!(only_a.changed.len(), 1);
    assert_eq!(only_a.files.len(), 1);

    let missing = graphs
      .impact(&ImpactQuery::new(vec!["src/nope.ts".to_owned()]), None)
      .unwrap();
    assert_eq!(missing.unmatched_files, vec!["src/nope.ts".to_owned()]);
    assert!(missing
      .next_step
      .as_deref()
      .unwrap_or_default()
      .contains("--config"));

    let _ = fs::remove_dir_all(&repo_a);
    let _ = fs::remove_dir_all(&repo_b);
  }

  #[test]
  fn multi_graph_impact_recounts_signals() {
    let repo_a = unique_tmp("impact-recount-a");
    let repo_b = unique_tmp("impact-recount-b");
    let nodes = || {
      vec![
        contract_node("fn:src/users.ts#save", "fn", "save", "src/users.ts"),
        contract_node(
          "column:public.users.user_id",
          "column",
          "user_id",
          "migrations/001_users.sql",
        ),
        contract_node("fn:src/users.spec.ts#t", "fn", "t", "src/users.spec.ts"),
      ]
    };
    let edges = || {
      vec![
        Edge::new(
          "fn:src/users.ts#save",
          "column:public.users.user_id",
          "WRITES",
          0.9,
        ),
        Edge::new(
          "fn:src/users.spec.ts#t",
          "fn:src/users.ts#save",
          "CALLS",
          0.9,
        ),
      ]
    };
    let config_a = write_graph_with_edges(&repo_a, nodes(), edges());
    let config_b = write_graph_with_edges(&repo_b, nodes(), edges());

    let mut graphs = MultiGraph::open(&[config_a, config_b]).unwrap();
    let query = ImpactQuery::new(vec!["src/users.ts".to_owned()]);
    let resp = graphs.impact(&query, None).unwrap();

    assert_eq!(resp.affected.len(), 2);
    assert_eq!(resp.checklist.len(), 2);
    assert_eq!(resp.summary.worst_severity, Some(ImpactSeverity::Critical));
    assert_eq!(resp.summary.severity_counts.critical, 2);
    // One hidden spec target per graph, summed.
    assert_eq!(resp.summary.test_targets_excluded, 2);

    let mut capped = query.clone();
    capped.limit = 1;
    let capped = graphs.impact(&capped, None).unwrap();
    assert_eq!(capped.affected.len(), 1);
    assert_eq!(capped.checklist.len(), 1);
    assert_eq!(capped.summary.severity_counts.critical, 1);
    // Not page-derived: the truncation must not hide what the filter removed.
    assert_eq!(capped.summary.test_targets_excluded, 2);

    let _ = fs::remove_dir_all(&repo_a);
    let _ = fs::remove_dir_all(&repo_b);
  }

  /// Same F1 regression across two graphs: `--limit 1` must keep the `high` d3
  /// route, and the merged omitted count must cover the hidden candidates.
  #[test]
  fn multi_graph_limit_keeps_farther_high() {
    let repo_a = unique_tmp("impact-limit-a");
    let repo_b = unique_tmp("impact-limit-b");
    let nodes = || {
      vec![
        contract_node("fn:src/leaf.ts#leaf", "fn", "leaf", "src/leaf.ts"),
        contract_node("mod:src/importer", "mod", "importer", "src/importer.ts"),
        contract_node("fn:src/deep.ts#caller", "fn", "caller", "src/deep.ts"),
        contract_node("fn:src/deep.ts#handler", "fn", "handler", "src/deep.ts"),
        contract_node(
          "route:GET /api/deep",
          "route",
          "GET /api/deep",
          "src/routes.ts",
        ),
      ]
    };
    let edges = || {
      vec![
        Edge::new("mod:src/importer", "fn:src/leaf.ts#leaf", "IMPORTS", 0.9),
        Edge::new("fn:src/deep.ts#caller", "fn:src/leaf.ts#leaf", "CALLS", 0.9),
        Edge::new(
          "fn:src/deep.ts#handler",
          "fn:src/deep.ts#caller",
          "CALLS",
          0.9,
        ),
        Edge::new(
          "route:GET /api/deep",
          "fn:src/deep.ts#handler",
          "HANDLES",
          0.9,
        ),
      ]
    };
    let config_a = write_graph_with_edges(&repo_a, nodes(), edges());
    let config_b = write_graph_with_edges(&repo_b, nodes(), edges());

    let mut graphs = MultiGraph::open(&[config_a, config_b]).unwrap();
    let mut query = ImpactQuery::new(vec!["src/leaf.ts".to_owned()]);
    let full = graphs.impact(&query, None).unwrap();
    assert_eq!(full.affected.len(), 8);

    query.limit = 1;
    let page = graphs.impact(&query, None).unwrap();
    assert_eq!(page.affected.len(), 1);
    assert_eq!(page.affected[0].node.id, "route:GET /api/deep");
    assert_eq!(page.affected[0].severity, ImpactSeverity::High);
    // 8 candidates across two graphs, one on the page.
    assert_eq!(page.summary.omitted_by_limit, 7);
    assert!(page.summary.partial);
    let step = page.next_step.as_deref().unwrap_or_default();
    assert!(step.contains("7 node(s) omitted"), "{step}");

    let only_a = graphs.impact(&query, Some("impact-limit-a")).unwrap();
    assert_eq!(only_a.affected.len(), 1);
    assert_eq!(only_a.affected[0].node.id, "route:GET /api/deep");
    assert_eq!(only_a.summary.omitted_by_limit, 3);

    let _ = fs::remove_dir_all(&repo_a);
    let _ = fs::remove_dir_all(&repo_b);
  }

  #[test]
  fn explain_single_graph_has_no_root() {
    let repo = unique_tmp("explain-single");
    let config = write_graph_with_edges(
      &repo,
      vec![fn_node("fn:a", "a"), fn_node("fn:b", "b")],
      vec![Edge::new("fn:a", "fn:b", "CALLS", 0.9)],
    );

    let mut graphs = MultiGraph::open(&[config]).unwrap();
    let resp = graphs.explain("b", DEFAULT_LIMIT, None).unwrap();
    assert_eq!(resp.symbol.status, "ok");
    assert_eq!(
      resp.node.as_ref().and_then(|node| node.root.as_deref()),
      None
    );
    assert_eq!(resp.incoming.len(), 1);

    let _ = fs::remove_dir_all(&repo);
  }

  #[test]
  fn explain_multi_graph_stamps_root_on_node() {
    let repo_a = unique_tmp("explain-root-a");
    let repo_b = unique_tmp("explain-root-b");
    let config_a = write_graph(&repo_a, vec![fn_node("fn:a::ping", "ping")]);
    let config_b = write_graph(&repo_b, vec![fn_node("fn:b::pong", "pong")]);

    let mut graphs = MultiGraph::open(&[config_a, config_b]).unwrap();
    let resp = graphs.explain("ping", DEFAULT_LIMIT, None).unwrap();
    let expected = fs::canonicalize(&repo_a).unwrap().display().to_string();
    assert_eq!(
      resp.node.as_ref().and_then(|node| node.root.as_deref()),
      Some(expected.as_str())
    );
    assert!(resp.symbol.candidates.is_empty());

    let _ = fs::remove_dir_all(&repo_a);
    let _ = fs::remove_dir_all(&repo_b);
  }

  #[test]
  fn explain_multi_graph_ambiguous_merges_candidates_with_roots() {
    let repo_a = unique_tmp("explain-amb-a");
    let repo_b = unique_tmp("explain-amb-b");
    let config_a = write_graph(&repo_a, vec![fn_node("fn:a::ping", "ping")]);
    let config_b = write_graph(&repo_b, vec![fn_node("fn:b::ping", "ping")]);

    let mut graphs = MultiGraph::open(&[config_a, config_b]).unwrap();
    let resp = graphs.explain("ping", DEFAULT_LIMIT, None).unwrap();
    assert_eq!(resp.symbol.status, "ambiguous");
    assert!(resp.node.is_none());
    assert_eq!(resp.symbol.candidates.len(), 2);
    assert!(resp.symbol.candidates.iter().all(|c| c.root.is_some()));

    let _ = fs::remove_dir_all(&repo_a);
    let _ = fs::remove_dir_all(&repo_b);
  }

  #[test]
  fn explain_root_filter_selects_one_graph() {
    let repo_a = unique_tmp("explain-filter-a");
    let repo_b = unique_tmp("explain-filter-b");
    let config_a = write_graph_with_edges(
      &repo_a,
      vec![
        fn_node("fn:a::ping", "ping"),
        fn_node("fn:a::caller", "caller"),
      ],
      vec![Edge::new("fn:a::caller", "fn:a::ping", "CALLS", 0.9)],
    );
    let config_b = write_graph(&repo_b, vec![fn_node("fn:b::ping", "ping")]);

    let filter = fs::canonicalize(&repo_a).unwrap().display().to_string();
    let mut graphs = MultiGraph::open(&[config_a, config_b]).unwrap();
    let resp = graphs
      .explain("ping", DEFAULT_LIMIT, Some(&filter))
      .unwrap();
    assert_eq!(resp.symbol.status, "ok");
    assert_eq!(
      resp.node.as_ref().and_then(|node| node.root.as_deref()),
      Some(filter.as_str())
    );
    assert!(resp.symbol.candidates.is_empty());

    let _ = fs::remove_dir_all(&repo_a);
    let _ = fs::remove_dir_all(&repo_b);
  }
}
