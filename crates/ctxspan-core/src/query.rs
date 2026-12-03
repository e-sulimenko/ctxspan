use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use serde::Serialize;

use crate::graph::Node;
use crate::memory::{
  effective_blast_radius_edge_kinds, effective_edge_kinds, effective_route_to_data_edge_kinds,
  MemoryGraph, SubgraphEdge,
};
use crate::store::{EdgeDirection, GraphStore, IncidentEdge};

pub const DEFAULT_LIMIT: usize = 50;
pub const BLAST_RADIUS_ADVISORY: &str =
  "Static analysis only. Dynamic SQL, ORM magic, and runtime-only paths may be missing.";

pub struct GraphQuery {
  store: GraphStore,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct NodeRef {
  pub id: String,
  pub kind: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub name: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub path: Option<String>,
  /// 1-based line of this symbol in `path`.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub line: Option<u32>,
  /// 1-based line of the CALLS site. Set on `callers` / `callees` only.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub call_line: Option<u32>,
  /// CALLS-edge confidence; set on `callers` / `callees` items only.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub confidence: Option<f32>,
  /// `"method"` (`Type.method`) or `"free"`; set on `find` matches with `kind == "fn"` only.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub fn_role: Option<String>,
  /// Absolute repo root; set when more than one graph is loaded.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub root: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Provenance {
  pub extractor: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub file: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub line: Option<u32>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EdgeRef {
  pub id: String,
  pub kind: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub name: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub path: Option<String>,
  pub edge_kind: String,
  pub direction: String,
  pub confidence: f32,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub provenance: Option<Provenance>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FindResponse {
  pub query: String,
  pub partial: bool,
  pub matches: Vec<NodeRef>,
}

/// One graph that contains a shared topic, route, or env id.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SharedSite {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub root: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub path: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub line: Option<u32>,
}

/// The same topic, route, or env id, listed once per graph. No cross-repo edges.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SharedName {
  pub id: String,
  pub kind: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub name: Option<String>,
  /// True when more than one loaded graph has this id.
  pub matched: bool,
  pub sites: Vec<SharedSite>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SharedResponse {
  pub query: String,
  pub partial: bool,
  pub names: Vec<SharedName>,
  /// Set when the query also matched nodes that are not a cross-graph name.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BoundariesResponse {
  #[serde(flatten)]
  pub symbol: SymbolResponse,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub origin: Option<String>,
  /// Modules outside this pkg, crate, or mod that IMPORT it.
  pub imported_by: Vec<NodeRef>,
  /// Pkgs and modules this origin IMPORTs that sit outside it.
  pub imports: Vec<NodeRef>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SymbolResponse {
  pub symbol: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub resolved_id: Option<String>,
  pub partial: bool,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub candidates: Vec<NodeRef>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CallersResponse {
  #[serde(flatten)]
  pub symbol: SymbolResponse,
  pub callers: Vec<NodeRef>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CalleesResponse {
  #[serde(flatten)]
  pub symbol: SymbolResponse,
  pub callees: Vec<NodeRef>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ReferencesResponse {
  #[serde(flatten)]
  pub symbol: SymbolResponse,
  pub references: Vec<EdgeRef>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct StatsResponse {
  pub total_nodes: usize,
  pub total_edges: usize,
  pub nodes: std::collections::HashMap<String, usize>,
  pub edges: std::collections::HashMap<String, usize>,
  /// MAX(file_hashes.indexed_at) as unix seconds; omitted if no hashes.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub indexed_at: Option<i64>,
  /// `now − indexed_at` in seconds; omitted if no hashes.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub index_age_seconds: Option<u64>,
  /// Per-graph stats when more than one graph is loaded.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub graphs: Option<Vec<GraphStats>>,
  /// Unix seconds when this GraphSession / MultiGraph was first opened.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub serve_started_at: Option<i64>,
  /// Unix seconds of the last petgraph rebuild in this process.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub memory_loaded_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GraphStats {
  pub root: String,
  pub config: String,
  pub total_nodes: usize,
  pub total_edges: usize,
  pub nodes: std::collections::HashMap<String, usize>,
  pub edges: std::collections::HashMap<String, usize>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub indexed_at: Option<i64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub index_age_seconds: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub serve_started_at: Option<i64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub memory_loaded_at: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct CoverageSummary {
  pub route_without_handles: usize,
  pub table_without_reads_writes: usize,
  pub ch_table_without_reads_writes: usize,
  pub collection_without_reads_writes: usize,
  pub gql_without_resolves: usize,
  pub total_holes: usize,
}

impl CoverageSummary {
  pub fn add(&mut self, other: &CoverageSummary) {
    self.route_without_handles += other.route_without_handles;
    self.table_without_reads_writes += other.table_without_reads_writes;
    self.ch_table_without_reads_writes += other.ch_table_without_reads_writes;
    self.collection_without_reads_writes += other.collection_without_reads_writes;
    self.gql_without_resolves += other.gql_without_resolves;
    self.total_holes += other.total_holes;
  }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CoverageHole {
  pub id: String,
  pub kind: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub name: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub path: Option<String>,
  pub missing: String,
  /// Absolute repo root; set when more than one graph is loaded.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub root: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CoverageResponse {
  pub summary: CoverageSummary,
  pub holes: Vec<CoverageHole>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SubgraphEdgeRef {
  pub src: String,
  pub dst: String,
  pub kind: String,
  pub confidence: f32,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub provenance: Option<Provenance>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct NeighborsResponse {
  #[serde(flatten)]
  pub symbol: SymbolResponse,
  pub depth: usize,
  pub edge_kinds: Vec<String>,
  pub nodes: Vec<NodeRef>,
  pub edges: Vec<SubgraphEdgeRef>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BlastRadiusResponse {
  #[serde(flatten)]
  pub symbol: SymbolResponse,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub origin: Option<String>,
  pub summary: String,
  pub depth: usize,
  pub edge_kinds: Vec<String>,
  pub nodes: Vec<NodeRef>,
  pub edges: Vec<SubgraphEdgeRef>,
  pub advisory: String,
  /// Neighbors the walk saw past `limit` and did not return.
  pub omitted_by_limit: usize,
  /// Set when the origin has none of the static edges that would make an empty walk a real radius.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub unlinked: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EnvUsageResponse {
  #[serde(flatten)]
  pub symbol: SymbolResponse,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub origin: Option<String>,
  pub readers: Vec<NodeRef>,
  pub documented_in: Vec<NodeRef>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RouteToDataResponse {
  #[serde(flatten)]
  pub symbol: SymbolResponse,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub origin: Option<String>,
  pub depth: usize,
  pub edge_kinds: Vec<String>,
  pub nodes: Vec<NodeRef>,
  pub edges: Vec<SubgraphEdgeRef>,
  pub omitted_by_limit: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub unlinked: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ResolveResult {
  Unique(String),
  Ambiguous(Vec<Node>),
  NotFound,
}

impl GraphQuery {
  pub fn open(path: &Path) -> Result<Self> {
    if !path.is_file() {
      bail!(
        "graph database not found at {}; run `ctxspan index` first",
        path.display()
      );
    }
    let store =
      GraphStore::open(path).with_context(|| format!("open graph database {}", path.display()))?;
    Ok(Self { store })
  }

  pub fn store(&self) -> &GraphStore {
    &self.store
  }

  pub(crate) fn resolve(&self, name: &str) -> Result<ResolveResult> {
    resolve_symbol(&self.store, name)
  }

  pub fn find(&self, name: &str, limit: usize) -> Result<FindResponse> {
    let total = self.store.count_matching_nodes(name)?;
    let matches = self
      .store
      .find_nodes(name, limit)?
      .into_iter()
      .map(find_node_ref)
      .collect();
    Ok(FindResponse {
      query: name.to_owned(),
      partial: total > limit,
      matches,
    })
  }

  pub fn callers(&self, name: &str, limit: usize) -> Result<CallersResponse> {
    let resolved = resolve_symbol(&self.store, name)?;
    let symbol = symbol_response(name, &resolved);
    let callers = match resolved {
      ResolveResult::Unique(id) => self
        .store
        .edges_in(&id, "CALLS")?
        .into_iter()
        .take(limit)
        .map(|(edge, node)| call_node_ref(node, edge.confidence, edge.source_line))
        .collect(),
      _ => Vec::new(),
    };
    Ok(CallersResponse { symbol, callers })
  }

  pub fn callees(&self, name: &str, limit: usize) -> Result<CalleesResponse> {
    let resolved = resolve_symbol(&self.store, name)?;
    let symbol = symbol_response(name, &resolved);
    let callees = match resolved {
      ResolveResult::Unique(id) => self
        .store
        .edges_out(&id, "CALLS")?
        .into_iter()
        .take(limit)
        .map(|(edge, node)| call_node_ref(node, edge.confidence, edge.source_line))
        .collect(),
      _ => Vec::new(),
    };
    Ok(CalleesResponse { symbol, callees })
  }

  pub fn references(&self, name: &str, limit: usize) -> Result<ReferencesResponse> {
    let resolved = resolve_symbol(&self.store, name)?;
    let symbol = symbol_response(name, &resolved);
    let references = match resolved {
      ResolveResult::Unique(id) => self
        .store
        .incident_edges(&id, &["DEFINES"])?
        .into_iter()
        .take(limit)
        .map(edge_ref)
        .collect(),
      _ => Vec::new(),
    };
    Ok(ReferencesResponse { symbol, references })
  }

  pub fn stats(&self) -> Result<StatsResponse> {
    let stats = self.store.stats()?;
    let (indexed_at, index_age_seconds) = match stats.indexed_at {
      Some(ts) if ts >= 0 => {
        let now = SystemTime::now()
          .duration_since(UNIX_EPOCH)
          .map(|d| d.as_secs())
          .unwrap_or(0);
        (Some(ts), Some(now.saturating_sub(ts as u64)))
      }
      _ => (None, None),
    };
    Ok(StatsResponse {
      total_nodes: stats.total_nodes,
      total_edges: stats.total_edges,
      nodes: stats.nodes_by_kind,
      edges: stats.edges_by_kind,
      indexed_at,
      index_age_seconds,
      graphs: None,
      serve_started_at: None,
      memory_loaded_at: None,
    })
  }

  pub fn coverage(&self, limit: usize) -> Result<CoverageResponse> {
    let rows = self.store.coverage_holes()?;
    let mut summary = CoverageSummary::default();
    for (node, _) in &rows {
      match node.kind.as_str() {
        "route" => summary.route_without_handles += 1,
        "table" => summary.table_without_reads_writes += 1,
        "ch_table" => summary.ch_table_without_reads_writes += 1,
        "collection" => summary.collection_without_reads_writes += 1,
        "gql" => summary.gql_without_resolves += 1,
        _ => {}
      }
    }
    summary.total_holes = summary.route_without_handles
      + summary.table_without_reads_writes
      + summary.ch_table_without_reads_writes
      + summary.collection_without_reads_writes
      + summary.gql_without_resolves;
    let holes = rows
      .into_iter()
      .take(limit)
      .map(|(node, missing)| CoverageHole {
        id: node.id,
        kind: node.kind,
        name: node.name,
        path: node.path,
        missing,
        root: None,
      })
      .collect();
    Ok(CoverageResponse { summary, holes })
  }

  pub fn neighbors(
    &self,
    name: &str,
    depth: usize,
    edge_kinds: Option<Vec<String>>,
    limit: usize,
  ) -> Result<NeighborsResponse> {
    let memory = MemoryGraph::from_store(&self.store)?;
    neighbors_with_memory(&self.store, &memory, name, depth, edge_kinds, limit)
  }

  pub fn blast_radius(
    &self,
    name: &str,
    depth: usize,
    edge_kinds: Option<Vec<String>>,
    limit: usize,
  ) -> Result<BlastRadiusResponse> {
    let memory = MemoryGraph::from_store(&self.store)?;
    blast_radius_with_memory(&self.store, &memory, name, depth, edge_kinds, limit)
  }

  pub fn env_usage(&self, name: &str, limit: usize) -> Result<EnvUsageResponse> {
    let resolved = resolve_symbol(&self.store, name)?;
    let symbol = symbol_response(name, &resolved);
    let (origin, readers, documented_in) = match resolved {
      ResolveResult::Unique(id) => {
        let readers = self
          .store
          .edges_in(&id, "READS")?
          .into_iter()
          .take(limit)
          .map(|(_, node)| node_ref(node))
          .collect();
        let documented_in = self
          .store
          .edges_in(&id, "DOCUMENTS")?
          .into_iter()
          .take(limit)
          .map(|(_, node)| node_ref(node))
          .collect();
        (Some(id), readers, documented_in)
      }
      _ => (None, Vec::new(), Vec::new()),
    };
    Ok(EnvUsageResponse {
      symbol,
      origin,
      readers,
      documented_in,
    })
  }

  pub fn route_to_data(
    &self,
    name: &str,
    depth: usize,
    edge_kinds: Option<Vec<String>>,
    limit: usize,
  ) -> Result<RouteToDataResponse> {
    let memory = MemoryGraph::from_store(&self.store)?;
    route_to_data_with_memory(&self.store, &memory, name, depth, edge_kinds, limit)
  }
}

pub fn neighbors_with_memory(
  store: &GraphStore,
  memory: &MemoryGraph,
  name: &str,
  depth: usize,
  edge_kinds: Option<Vec<String>>,
  limit: usize,
) -> Result<NeighborsResponse> {
  if depth > crate::memory::MAX_NEIGHBORS_DEPTH {
    anyhow::bail!(
      "depth {depth} exceeds maximum {}",
      crate::memory::MAX_NEIGHBORS_DEPTH
    );
  }

  let (edge_kind_labels, edge_kind_filter) = effective_edge_kinds(edge_kinds);
  let resolved = resolve_symbol(store, name)?;
  let mut symbol = symbol_response(name, &resolved);

  let (nodes, edges, subgraph_partial) = match resolved {
    ResolveResult::Unique(id) => {
      let subgraph = memory.neighbors(&id, depth, edge_kind_filter.as_ref(), limit)?;
      (
        subgraph.nodes.into_iter().map(node_ref).collect(),
        subgraph.edges.into_iter().map(subgraph_edge_ref).collect(),
        subgraph.partial,
      )
    }
    _ => (Vec::new(), Vec::new(), false),
  };

  let partial = symbol.partial || subgraph_partial;
  symbol.partial = partial;

  Ok(NeighborsResponse {
    symbol,
    depth,
    edge_kinds: edge_kind_labels,
    nodes,
    edges,
  })
}

pub fn blast_radius_with_memory(
  store: &GraphStore,
  memory: &MemoryGraph,
  name: &str,
  depth: usize,
  edge_kinds: Option<Vec<String>>,
  limit: usize,
) -> Result<BlastRadiusResponse> {
  if depth > crate::memory::MAX_NEIGHBORS_DEPTH {
    anyhow::bail!(
      "depth {depth} exceeds maximum {}",
      crate::memory::MAX_NEIGHBORS_DEPTH
    );
  }

  let (edge_kind_labels, edge_kind_filter) = effective_blast_radius_edge_kinds(edge_kinds);
  let resolved = resolve_symbol(store, name)?;
  let mut symbol = symbol_response(name, &resolved);

  let (origin, nodes, edges, subgraph_partial, omitted_by_limit) = match resolved {
    ResolveResult::Unique(id) => {
      let subgraph = memory.blast_radius(&id, depth, Some(&edge_kind_filter), limit)?;
      (
        Some(id),
        subgraph.nodes.into_iter().map(node_ref).collect(),
        subgraph.edges.into_iter().map(subgraph_edge_ref).collect(),
        subgraph.partial,
        subgraph.omitted,
      )
    }
    _ => (None, Vec::new(), Vec::new(), false, 0),
  };

  let unlinked = match &origin {
    Some(id) => unlinked_reason(store, id)?,
    None => None,
  };
  let partial = symbol.partial || subgraph_partial || unlinked.is_some();
  symbol.partial = partial;
  let summary = impact_summary(nodes.len(), omitted_by_limit, unlinked.as_deref());

  Ok(BlastRadiusResponse {
    symbol,
    origin,
    summary,
    depth,
    edge_kinds: edge_kind_labels,
    nodes,
    edges,
    advisory: BLAST_RADIUS_ADVISORY.to_owned(),
    omitted_by_limit,
    unlinked,
  })
}

pub fn route_to_data_with_memory(
  store: &GraphStore,
  memory: &MemoryGraph,
  name: &str,
  depth: usize,
  edge_kinds: Option<Vec<String>>,
  limit: usize,
) -> Result<RouteToDataResponse> {
  if depth > crate::memory::MAX_NEIGHBORS_DEPTH {
    anyhow::bail!(
      "depth {depth} exceeds maximum {}",
      crate::memory::MAX_NEIGHBORS_DEPTH
    );
  }

  let (edge_kind_labels, edge_kind_filter) = effective_route_to_data_edge_kinds(edge_kinds);
  let resolved = resolve_symbol(store, name)?;
  let mut symbol = symbol_response(name, &resolved);

  let (origin, nodes, edges, subgraph_partial, omitted_by_limit) = match resolved {
    ResolveResult::Unique(id) => {
      let subgraph = memory.route_to_data(&id, depth, Some(&edge_kind_filter), limit)?;
      (
        Some(id),
        subgraph.nodes.into_iter().map(node_ref).collect(),
        subgraph.edges.into_iter().map(subgraph_edge_ref).collect(),
        subgraph.partial,
        subgraph.omitted,
      )
    }
    _ => (None, Vec::new(), Vec::new(), false, 0),
  };

  let unlinked = match &origin {
    Some(id) => route_unlinked(store, id, &edges, omitted_by_limit > 0)?,
    None => None,
  };
  let partial = symbol.partial || subgraph_partial || unlinked.is_some();
  symbol.partial = partial;

  Ok(RouteToDataResponse {
    symbol,
    origin,
    depth,
    edge_kinds: edge_kind_labels,
    nodes,
    edges,
    omitted_by_limit,
    unlinked,
  })
}

fn impact_summary(count: usize, omitted: usize, unlinked: Option<&str>) -> String {
  let mut summary = format!("possibly_affected: {count} nodes");
  if omitted > 0 {
    summary.push_str(&format!("; omitted_by_limit: {omitted}"));
  }
  if let Some(note) = unlinked {
    summary.push_str("; ");
    summary.push_str(note);
  }
  summary
}

fn unlinked_reason(store: &GraphStore, id: &str) -> Result<Option<String>> {
  let Some(node) = store.get_node(id)? else {
    return Ok(None);
  };
  let incoming = |kind: &str| -> Result<usize> { Ok(store.edges_in(id, kind)?.len()) };
  Ok(match node.kind.as_str() {
    "column" | "table" | "collection" | "ch_table" | "ch_column" | "ch_mv" => {
      if incoming("READS")? + incoming("WRITES")? == 0 {
        Some(
          "no static READS or WRITES on this node. Dynamic SQL, ident, and ORM calls are not in the graph."
            .to_owned(),
        )
      } else {
        None
      }
    }
    "env" => {
      if incoming("READS")? == 0 {
        Some("no static READS on this env var.".to_owned())
      } else {
        None
      }
    }
    "topic" | "queue" | "exchange" => {
      if incoming("PUBLISHES")? + incoming("CONSUMES")? == 0 {
        Some("no static PUBLISHES or CONSUMES on this node.".to_owned())
      } else {
        None
      }
    }
    _ => None,
  })
}

fn route_unlinked(
  store: &GraphStore,
  id: &str,
  edges: &[SubgraphEdgeRef],
  truncated: bool,
) -> Result<Option<String>> {
  let Some(node) = store.get_node(id)? else {
    return Ok(None);
  };
  let outgoing = |kind: &str| -> Result<usize> { Ok(store.edges_out(id, kind)?.len()) };
  if node.kind == "route" && outgoing("HANDLES")? == 0 {
    return Ok(Some(
      "no HANDLES from this route. Dynamic and anonymous handlers are not in the graph.".to_owned(),
    ));
  }
  if node.kind == "gql" && outgoing("RESOLVES")? == 0 {
    return Ok(Some("no RESOLVES from this operation.".to_owned()));
  }
  if truncated || !matches!(node.kind.as_str(), "route" | "gql") {
    return Ok(None);
  }
  let has_data = edges.iter().any(|edge| {
    matches!(
      edge.kind.as_str(),
      "READS" | "WRITES" | "PUBLISHES" | "CONSUMES"
    )
  });
  if has_data {
    Ok(None)
  } else {
    Ok(Some(
      "no static READS, WRITES, PUBLISHES, or CONSUMES on this path. That is not proof the route touches no data."
        .to_owned(),
    ))
  }
}

fn resolve_symbol(store: &GraphStore, name: &str) -> Result<ResolveResult> {
  if let Some(node) = store.get_node(name)? {
    return Ok(ResolveResult::Unique(node.id));
  }

  let matches = store.find_nodes(name, DEFAULT_LIMIT + 1)?;
  match matches.len() {
    0 => Ok(ResolveResult::NotFound),
    1 => Ok(ResolveResult::Unique(matches[0].id.clone())),
    _ => Ok(ResolveResult::Ambiguous(matches)),
  }
}

fn symbol_response(name: &str, resolved: &ResolveResult) -> SymbolResponse {
  match resolved {
    ResolveResult::Unique(id) => SymbolResponse {
      symbol: name.to_owned(),
      resolved_id: Some(id.clone()),
      partial: false,
      candidates: Vec::new(),
    },
    ResolveResult::NotFound => SymbolResponse {
      symbol: name.to_owned(),
      resolved_id: None,
      partial: false,
      candidates: Vec::new(),
    },
    ResolveResult::Ambiguous(nodes) => SymbolResponse {
      symbol: name.to_owned(),
      resolved_id: None,
      partial: true,
      candidates: nodes.iter().cloned().map(node_ref).collect(),
    },
  }
}

pub(crate) fn node_ref(node: Node) -> NodeRef {
  NodeRef {
    id: node.id,
    kind: node.kind,
    name: node.name,
    path: node.path,
    line: node.line,
    call_line: None,
    confidence: None,
    fn_role: None,
    root: None,
  }
}

fn find_node_ref(node: Node) -> NodeRef {
  let fn_role = fn_role_for(&node.kind, &node.id, node.name.as_deref());
  NodeRef {
    id: node.id,
    kind: node.kind,
    name: node.name,
    path: node.path,
    line: node.line,
    call_line: None,
    confidence: None,
    fn_role,
    root: None,
  }
}

fn call_node_ref(node: Node, confidence: f32, call_line: Option<u32>) -> NodeRef {
  NodeRef {
    id: node.id,
    kind: node.kind,
    name: node.name,
    path: node.path,
    line: node.line,
    call_line,
    confidence: Some(confidence),
    fn_role: None,
    root: None,
  }
}

/// Last `#` or `::` segment of a `fn:` id (`S.m`, `User.save`, `drop`).
fn last_fn_segment(id: &str) -> &str {
  if let Some((_, after_hash)) = id.rsplit_once('#') {
    after_hash
  } else if let Some((_, after_colon)) = id.rsplit_once("::") {
    after_colon
  } else {
    id.rsplit_once(':').map(|(_, rest)| rest).unwrap_or(id)
  }
}

fn fn_role_for(kind: &str, id: &str, name: Option<&str>) -> Option<String> {
  if kind != "fn" {
    return None;
  }
  let last = last_fn_segment(id);
  let is_method = last.contains('.') || name.is_some_and(|n| n.contains('.'));
  Some(if is_method { "method" } else { "free" }.to_owned())
}

fn provenance(
  extractor: Option<String>,
  file: Option<String>,
  line: Option<u32>,
) -> Option<Provenance> {
  extractor.map(|extractor| Provenance {
    extractor,
    file,
    line,
  })
}

fn subgraph_edge_ref(edge: SubgraphEdge) -> SubgraphEdgeRef {
  SubgraphEdgeRef {
    src: edge.src,
    dst: edge.dst,
    kind: edge.kind,
    confidence: edge.confidence,
    provenance: provenance(edge.source_extractor, edge.source_path, edge.source_line),
  }
}

fn edge_ref(incident: IncidentEdge) -> EdgeRef {
  EdgeRef {
    id: incident.neighbor.id,
    kind: incident.neighbor.kind,
    name: incident.neighbor.name,
    path: incident.neighbor.path,
    edge_kind: incident.edge.kind,
    direction: match incident.direction {
      EdgeDirection::In => "in".to_owned(),
      EdgeDirection::Out => "out".to_owned(),
    },
    confidence: incident.edge.confidence,
    provenance: provenance(
      incident.edge.source_extractor,
      incident.edge.source_path,
      incident.edge.source_line,
    ),
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::extractor::ExtractResult;
  use crate::graph::{Edge, Node};
  use std::fs;
  use std::time::{SystemTime, UNIX_EPOCH};

  fn temp_db_path() -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
      "ctxspan-query-{}-{}",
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
          id: "mod:demo".to_owned(),
          kind: "mod".to_owned(),
          name: Some("demo".to_owned()),
          path: Some("src/lib.rs".to_owned()),

          line: None,
        },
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
        Node {
          id: "fn:demo::helper".to_owned(),
          kind: "fn".to_owned(),
          name: Some("helper".to_owned()),
          path: Some("src/other.rs".to_owned()),

          line: None,
        },
        Node {
          id: "fn:other::helper".to_owned(),
          kind: "fn".to_owned(),
          name: Some("helper".to_owned()),
          path: Some("src/more.rs".to_owned()),

          line: None,
        },
      ],
      edges: vec![
        Edge::new("mod:demo", "fn:demo::a", "DEFINES", 1.0),
        Edge::new("fn:demo::a", "fn:demo::b", "CALLS", 0.9),
        Edge::new("mod:demo", "fn:demo::helper", "IMPORTS", 0.85),
      ],
    }
  }

  fn setup_query() -> (std::path::PathBuf, GraphQuery) {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store.replace_all(&sample_graph(), "test").unwrap();
    let query = GraphQuery::open(&path).unwrap();
    (path, query)
  }

  #[test]
  fn find_by_short_name_and_full_id() {
    let (path, query) = setup_query();

    let by_name = query.find("b", DEFAULT_LIMIT).unwrap();
    assert_eq!(by_name.matches.len(), 1);
    assert_eq!(by_name.matches[0].id, "fn:demo::b");
    assert!(!by_name.partial);

    let by_id = query.find("fn:demo::a", DEFAULT_LIMIT).unwrap();
    assert_eq!(by_id.matches.len(), 1);
    assert_eq!(by_id.matches[0].id, "fn:demo::a");

    let _ = fs::remove_file(path);
  }

  #[test]
  fn find_hash_suffix_and_class_method() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            Node {
              id: "fn:demo::b".to_owned(),
              kind: "fn".to_owned(),
              name: Some("b".to_owned()),
              path: Some("src/lib.rs".to_owned()),

              line: None,
            },
            Node {
              id: "component:src/UserCard.tsx#UserCard".to_owned(),
              kind: "component".to_owned(),
              name: None,
              path: Some("src/UserCard.tsx".to_owned()),

              line: None,
            },
            Node {
              id: "fn:src/user.ts#UserController.getRoles".to_owned(),
              kind: "fn".to_owned(),
              name: Some("UserController.getRoles".to_owned()),
              path: Some("src/user.ts".to_owned()),

              line: None,
            },
          ],
          edges: vec![],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let rust = query.find("b", DEFAULT_LIMIT).unwrap();
    assert_eq!(rust.matches.len(), 1);
    assert_eq!(rust.matches[0].id, "fn:demo::b");
    assert_eq!(rust.matches[0].fn_role.as_deref(), Some("free"));
    assert!(!rust.partial);

    let card = query.find("UserCard", DEFAULT_LIMIT).unwrap();
    assert_eq!(card.matches.len(), 1);
    assert_eq!(card.matches[0].id, "component:src/UserCard.tsx#UserCard");
    assert!(card.matches[0].fn_role.is_none());

    let method = query.find("getRoles", DEFAULT_LIMIT).unwrap();
    assert_eq!(method.matches.len(), 1);
    assert_eq!(
      method.matches[0].id,
      "fn:src/user.ts#UserController.getRoles"
    );
    assert_eq!(method.matches[0].fn_role.as_deref(), Some("method"));

    let qualified = query
      .find("UserController.getRoles", DEFAULT_LIMIT)
      .unwrap();
    assert_eq!(qualified.matches.len(), 1);
    assert_eq!(
      qualified.matches[0].id,
      "fn:src/user.ts#UserController.getRoles"
    );

    let _ = fs::remove_file(path);
  }

  #[test]
  fn find_fn_role_method_vs_free() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            Node {
              id: "fn:demo::S.m".to_owned(),
              kind: "fn".to_owned(),
              name: Some("S.m".to_owned()),
              path: Some("src/lib.rs".to_owned()),

              line: None,
            },
            Node {
              id: "fn:demo::drop".to_owned(),
              kind: "fn".to_owned(),
              name: Some("drop".to_owned()),
              path: Some("src/lib.rs".to_owned()),

              line: None,
            },
            Node {
              id: "fn:file.ts#User.save".to_owned(),
              kind: "fn".to_owned(),
              name: Some("User.save".to_owned()),
              path: Some("file.ts".to_owned()),

              line: None,
            },
          ],
          edges: vec![],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let method = query.find("S.m", DEFAULT_LIMIT).unwrap();
    assert_eq!(method.matches.len(), 1);
    assert_eq!(method.matches[0].id, "fn:demo::S.m");
    assert_eq!(method.matches[0].fn_role.as_deref(), Some("method"));
    assert!(method.matches[0].confidence.is_none());
    let method_json = serde_json::to_value(&method).unwrap();
    assert_eq!(method_json["matches"][0]["fn_role"], "method");
    assert!(method_json["matches"][0].get("confidence").is_none());

    let free = query.find("drop", DEFAULT_LIMIT).unwrap();
    assert_eq!(free.matches.len(), 1);
    assert_eq!(free.matches[0].id, "fn:demo::drop");
    assert_eq!(free.matches[0].fn_role.as_deref(), Some("free"));
    let free_json = serde_json::to_value(&free).unwrap();
    assert_eq!(free_json["matches"][0]["fn_role"], "free");

    let ts_method = query.find("save", DEFAULT_LIMIT).unwrap();
    assert_eq!(ts_method.matches.len(), 1);
    assert_eq!(ts_method.matches[0].fn_role.as_deref(), Some("method"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn find_ambiguous_sets_partial() {
    let (path, query) = setup_query();

    let result = query.find("helper", DEFAULT_LIMIT).unwrap();
    assert_eq!(result.matches.len(), 2);
    assert!(!result.partial);

    let _ = fs::remove_file(path);
  }

  #[test]
  fn callers_and_callees() {
    let (path, query) = setup_query();

    let callers = query.callers("b", DEFAULT_LIMIT).unwrap();
    assert_eq!(callers.symbol.resolved_id.as_deref(), Some("fn:demo::b"));
    assert_eq!(callers.callers.len(), 1);
    assert_eq!(callers.callers[0].id, "fn:demo::a");
    assert_eq!(callers.callers[0].confidence, Some(0.9));
    let callers_json = serde_json::to_value(&callers).unwrap();
    assert_eq!(
      callers_json["callers"][0]["confidence"],
      serde_json::json!(0.9f32)
    );
    assert!(callers_json["callers"][0].get("fn_role").is_none());

    let callees = query.callees("a", DEFAULT_LIMIT).unwrap();
    assert_eq!(callees.callees.len(), 1);
    assert_eq!(callees.callees[0].id, "fn:demo::b");
    assert_eq!(callees.callees[0].confidence, Some(0.9));
    let callees_json = serde_json::to_value(&callees).unwrap();
    assert_eq!(
      callees_json["callees"][0]["confidence"],
      serde_json::json!(0.9f32)
    );

    let _ = fs::remove_file(path);
  }

  #[test]
  fn ambiguous_symbol_returns_candidates_without_edges() {
    let (path, query) = setup_query();

    let callers = query.callers("helper", DEFAULT_LIMIT).unwrap();
    assert!(callers.symbol.partial);
    assert_eq!(callers.symbol.candidates.len(), 2);
    assert!(callers.callers.is_empty());

    let _ = fs::remove_file(path);
  }

  #[test]
  fn references_excludes_defines() {
    let (path, query) = setup_query();

    let refs = query.references("a", DEFAULT_LIMIT).unwrap();
    assert!(refs.references.iter().all(|r| r.edge_kind != "DEFINES"));
    assert!(refs
      .references
      .iter()
      .any(|r| r.edge_kind == "CALLS" && r.direction == "out"));
    assert!(refs
      .references
      .iter()
      .all(|r| { r.provenance.as_ref().map(|p| p.extractor.as_str()) == Some("test") }));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn stats_counts() {
    let (path, query) = setup_query();

    let stats = query.stats().unwrap();
    assert_eq!(stats.total_nodes, 5);
    assert_eq!(stats.total_edges, 3);
    assert_eq!(stats.nodes.get("fn"), Some(&4));
    assert_eq!(stats.edges.get("CALLS"), Some(&1));
    assert!(stats.indexed_at.is_none());
    assert!(stats.index_age_seconds.is_none());
    let json = serde_json::to_value(&stats).unwrap();
    assert!(json.get("indexed_at").is_none());
    assert!(json.get("index_age_seconds").is_none());
    assert!(json.get("graphs").is_none());

    let _ = fs::remove_file(path);
  }

  #[test]
  fn stats_includes_index_age_after_index() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store.replace_all(&sample_graph(), "test").unwrap();
    store
      .upsert_file_hashes(&[("src/lib.rs".to_owned(), "hash".to_owned())])
      .unwrap();
    drop(store);
    let query = GraphQuery::open(&path).unwrap();

    let stats = query.stats().unwrap();
    let indexed_at = stats.indexed_at.expect("indexed_at after file_hashes");
    assert!(indexed_at > 0);
    let age = stats
      .index_age_seconds
      .expect("index_age_seconds after file_hashes");
    assert!(
      age < 60,
      "just-indexed graph should have a small index_age_seconds, got {age}"
    );
    let json = serde_json::to_value(&stats).unwrap();
    assert!(json["indexed_at"].as_i64().unwrap() > 0);
    assert!(json["index_age_seconds"].as_u64().is_some());

    let _ = fs::remove_file(path);
  }

  #[test]
  fn neighbors_from_resolved_symbol() {
    let (path, query) = setup_query();

    let result = query.neighbors("b", 1, None, DEFAULT_LIMIT).unwrap();
    assert_eq!(result.symbol.resolved_id.as_deref(), Some("fn:demo::b"));
    assert!(result.nodes.iter().any(|n| n.id == "fn:demo::a"));
    assert!(result
      .edges
      .iter()
      .any(|e| { e.src == "fn:demo::a" && e.dst == "fn:demo::b" && e.kind == "CALLS" }));
    assert!(result
      .edges
      .iter()
      .all(|e| { e.provenance.as_ref().map(|p| p.extractor.as_str()) == Some("test") }));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn blast_radius_incoming_from_column() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            Node {
              id: "column:public.users.user_id".to_owned(),
              kind: "column".to_owned(),
              name: Some("user_id".to_owned()),
              path: None,

              line: None,
            },
            Node {
              id: "fn:demo::save_user".to_owned(),
              kind: "fn".to_owned(),
              name: Some("save_user".to_owned()),
              path: Some("src/lib.rs".to_owned()),

              line: None,
            },
            Node {
              id: "route:POST /api/users".to_owned(),
              kind: "route".to_owned(),
              name: Some("POST /api/users".to_owned()),
              path: Some("src/lib.rs".to_owned()),

              line: None,
            },
          ],
          edges: vec![
            Edge::new(
              "fn:demo::save_user",
              "column:public.users.user_id",
              "WRITES",
              0.85,
            ),
            Edge::new(
              "route:POST /api/users",
              "fn:demo::save_user",
              "HANDLES",
              0.9,
            ),
          ],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let result = query
      .blast_radius("column:public.users.user_id", 2, None, DEFAULT_LIMIT)
      .unwrap();
    assert_eq!(
      result.origin.as_deref(),
      Some("column:public.users.user_id")
    );
    assert_eq!(result.summary, "possibly_affected: 3 nodes");
    assert_eq!(result.omitted_by_limit, 0);
    assert!(result.unlinked.is_none());
    assert!(!result.symbol.partial);
    assert!(result.nodes.iter().any(|n| n.id == "fn:demo::save_user"));
    assert!(result.nodes.iter().any(|n| n.id == "route:POST /api/users"));
    assert!(result
      .edges
      .iter()
      .all(|e| { e.provenance.as_ref().map(|p| p.extractor.as_str()) == Some("test") }));
    assert!(result.edges.iter().any(|e| e.kind == "WRITES"));
    assert!(result.edges.iter().any(|e| e.kind == "HANDLES"));
    assert_eq!(result.advisory, BLAST_RADIUS_ADVISORY);
    assert!(!result.summary.to_lowercase().contains("safe"));
    assert!(!result.advisory.to_lowercase().contains("safe"));
    let json = serde_json::to_string(&result).unwrap();
    assert!(json.contains("\"extractor\":\"test\""));
    assert!(!json.to_lowercase().contains("safe"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn blast_radius_limit_sets_partial() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            Node {
              id: "column:public.users.user_id".to_owned(),
              kind: "column".to_owned(),
              name: Some("user_id".to_owned()),
              path: None,

              line: None,
            },
            Node {
              id: "fn:demo::save_user".to_owned(),
              kind: "fn".to_owned(),
              name: Some("save_user".to_owned()),
              path: Some("src/lib.rs".to_owned()),

              line: None,
            },
            Node {
              id: "route:POST /api/users".to_owned(),
              kind: "route".to_owned(),
              name: Some("POST /api/users".to_owned()),
              path: Some("src/lib.rs".to_owned()),

              line: None,
            },
          ],
          edges: vec![
            Edge::new(
              "fn:demo::save_user",
              "column:public.users.user_id",
              "WRITES",
              0.85,
            ),
            Edge::new(
              "route:POST /api/users",
              "fn:demo::save_user",
              "HANDLES",
              0.9,
            ),
          ],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let result = query
      .blast_radius("column:public.users.user_id", 2, None, 1)
      .unwrap();
    assert!(result.symbol.partial);
    assert_eq!(result.omitted_by_limit, 1);
    assert!(result.summary.contains("omitted_by_limit: 1"));
    assert!(result.unlinked.is_none());

    let _ = fs::remove_file(path);
  }

  #[test]
  fn blast_radius_unlinked_column_is_partial() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![Node {
            id: "column:public.users.email".to_owned(),
            kind: "column".to_owned(),
            name: Some("email".to_owned()),
            path: None,
            line: None,
          }],
          edges: vec![],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let result = query
      .blast_radius("column:public.users.email", 2, None, DEFAULT_LIMIT)
      .unwrap();
    assert!(result.symbol.partial);
    assert_eq!(result.omitted_by_limit, 0);
    assert_eq!(result.nodes.len(), 1);
    let note = result.unlinked.expect("unlinked");
    assert!(note.contains("no static READS or WRITES"));
    assert!(result.summary.contains(&note));
    assert!(result.summary.starts_with("possibly_affected: 1 nodes"));
    assert!(!result.summary.to_lowercase().contains("safe"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn route_to_data_without_handler_is_unlinked() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![Node {
            id: "route:GET /health".to_owned(),
            kind: "route".to_owned(),
            name: Some("GET /health".to_owned()),
            path: Some("src/app.ts".to_owned()),
            line: None,
          }],
          edges: vec![],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let result = query
      .route_to_data("GET /health", 2, None, DEFAULT_LIMIT)
      .unwrap();
    assert!(result.symbol.partial);
    let note = result.unlinked.expect("unlinked");
    assert!(note.contains("no HANDLES"));
    assert!(!note.to_lowercase().contains("safe"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn route_to_data_handler_without_data_is_unlinked() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            Node {
              id: "route:GET /health".to_owned(),
              kind: "route".to_owned(),
              name: Some("GET /health".to_owned()),
              path: Some("src/app.ts".to_owned()),
              line: None,
            },
            Node {
              id: "fn:src/app.ts#health".to_owned(),
              kind: "fn".to_owned(),
              name: Some("health".to_owned()),
              path: Some("src/app.ts".to_owned()),
              line: None,
            },
          ],
          edges: vec![Edge::new(
            "route:GET /health",
            "fn:src/app.ts#health",
            "HANDLES",
            0.9,
          )],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let result = query
      .route_to_data("GET /health", 2, None, DEFAULT_LIMIT)
      .unwrap();
    assert!(result.symbol.partial);
    let note = result.unlinked.expect("unlinked");
    assert!(note.contains("not proof the route touches no data"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn env_usage_readers_and_documents_without_values() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            Node {
              id: "env:JWT_SECRET".to_owned(),
              kind: "env".to_owned(),
              name: Some("JWT_SECRET".to_owned()),
              path: Some(".env.example".to_owned()),

              line: None,
            },
            Node {
              id: "fn:demo::verify_token".to_owned(),
              kind: "fn".to_owned(),
              name: Some("verify_token".to_owned()),
              path: Some("src/auth.ts".to_owned()),

              line: None,
            },
            Node {
              id: "file:.env.example".to_owned(),
              kind: "file".to_owned(),
              name: Some(".env.example".to_owned()),
              path: Some(".env.example".to_owned()),

              line: None,
            },
          ],
          edges: vec![
            Edge::new("fn:demo::verify_token", "env:JWT_SECRET", "READS", 0.95),
            Edge::new("file:.env.example", "env:JWT_SECRET", "DOCUMENTS", 0.95),
          ],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let result = query.env_usage("JWT_SECRET", DEFAULT_LIMIT).unwrap();
    assert_eq!(result.origin.as_deref(), Some("env:JWT_SECRET"));
    assert!(result
      .readers
      .iter()
      .any(|n| n.id == "fn:demo::verify_token"));
    assert!(result
      .documented_in
      .iter()
      .any(|n| n.id == "file:.env.example"));
    let json = serde_json::to_string(&result).unwrap();
    assert!(!json.contains("changeme"));
    assert!(!json.contains("\"value\""));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn route_to_data_outgoing_from_route() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            Node {
              id: "route:POST /api/users".to_owned(),
              kind: "route".to_owned(),
              name: Some("POST /api/users".to_owned()),
              path: Some("src/lib.rs".to_owned()),

              line: None,
            },
            Node {
              id: "fn:demo::create_user".to_owned(),
              kind: "fn".to_owned(),
              name: Some("create_user".to_owned()),
              path: Some("src/lib.rs".to_owned()),

              line: None,
            },
            Node {
              id: "column:public.users.user_id".to_owned(),
              kind: "column".to_owned(),
              name: Some("user_id".to_owned()),
              path: None,

              line: None,
            },
          ],
          edges: vec![
            Edge::new(
              "route:POST /api/users",
              "fn:demo::create_user",
              "HANDLES",
              0.9,
            ),
            Edge::new(
              "fn:demo::create_user",
              "column:public.users.user_id",
              "WRITES",
              0.85,
            ),
          ],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let result = query
      .route_to_data("POST /api/users", 2, None, DEFAULT_LIMIT)
      .unwrap();
    assert_eq!(result.origin.as_deref(), Some("route:POST /api/users"));
    assert!(result.nodes.iter().any(|n| n.id == "fn:demo::create_user"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "column:public.users.user_id"));
    assert!(result
      .edges
      .iter()
      .all(|e| { e.provenance.as_ref().map(|p| p.extractor.as_str()) == Some("test") }));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn route_to_data_includes_incoming_calls() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            Node {
              id: "route:POST /api/users".to_owned(),
              kind: "route".to_owned(),
              name: Some("POST /api/users".to_owned()),
              path: Some("src/app.ts".to_owned()),

              line: None,
            },
            Node {
              id: "fn:src/users.ts#createUser".to_owned(),
              kind: "fn".to_owned(),
              name: Some("createUser".to_owned()),
              path: Some("src/users.ts".to_owned()),

              line: None,
            },
            Node {
              id: "column:public.users.user_id".to_owned(),
              kind: "column".to_owned(),
              name: Some("user_id".to_owned()),
              path: None,

              line: None,
            },
            Node {
              id: "component:src/RegisterForm.tsx#RegisterForm".to_owned(),
              kind: "component".to_owned(),
              name: Some("RegisterForm".to_owned()),
              path: Some("src/RegisterForm.tsx".to_owned()),

              line: None,
            },
          ],
          edges: vec![
            Edge::new(
              "route:POST /api/users",
              "fn:src/users.ts#createUser",
              "HANDLES",
              0.9,
            ),
            Edge::new(
              "fn:src/users.ts#createUser",
              "column:public.users.user_id",
              "WRITES",
              0.85,
            ),
            Edge::new(
              "component:src/RegisterForm.tsx#RegisterForm",
              "route:POST /api/users",
              "CALLS",
              0.7,
            ),
          ],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let result = query
      .route_to_data("POST /api/users", 2, None, DEFAULT_LIMIT)
      .unwrap();
    assert_eq!(result.origin.as_deref(), Some("route:POST /api/users"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "component:src/RegisterForm.tsx#RegisterForm"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "fn:src/users.ts#createUser"));
    assert!(result.edges.iter().any(|e| {
      e.src == "component:src/RegisterForm.tsx#RegisterForm"
        && e.dst == "route:POST /api/users"
        && e.kind == "CALLS"
    }));

    let _ = fs::remove_file(path);
  }
}
