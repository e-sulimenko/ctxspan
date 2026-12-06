use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use serde::Serialize;

use crate::graph::Node;
use crate::indexer::IndexTimings;
use crate::memory::{
  effective_blast_radius_edge_kinds, effective_edge_kinds, effective_path_kinds,
  effective_route_to_data_edge_kinds, CycleHit, HubHit, MemoryGraph, ModuleGraph, PathDirection,
  PathReason, PathStatus, SubgraphEdge,
};
use crate::store::{EdgeDirection, GraphStore, IncidentEdge};

pub const DEFAULT_LIMIT: usize = 50;
pub const BLAST_RADIUS_ADVISORY: &str =
  "Static analysis only. Dynamic SQL, ORM magic, and runtime-only paths may be missing.";

/// `unlinked` reason for a route with no HANDLES; shared with `route_to_data` and `explain`.
pub(crate) const UNLINKED_NO_HANDLER: &str =
  "no HANDLES from this route. Dynamic and anonymous handlers are not in the graph.";

/// `unlinked` reason for a GraphQL operation with no RESOLVES.
pub(crate) const UNLINKED_NO_RESOLVER: &str = "no RESOLVES from this operation.";

/// Shown on every cycle list. An empty `cycles` array is not a runtime proof.
pub const CYCLES_NOTE: &str =
  "Static cycles only. An empty list does not prove the running program has no cycles.";

pub const CYCLES_UNKNOWN_KIND_NOTE: &str = "cycles reads CALLS or IMPORTS";

pub const CYCLES_MULTI_GRAPH_NOTE: &str = "cycles reads one graph; pass root";

/// Shown on every hub list. A missing incoming edge is not proof the function is unused.
pub const HUBS_NOTE: &str =
  "Static CALLS only. No incoming edge is not proof the function is unused.";

pub const HUBS_MULTI_GRAPH_NOTE: &str = "hubs reads one graph; pass root";

pub const MODULES_NOTE: &str =
  "Modules linked by IMPORTS. The canvas keeps the modules with the most links.";

pub const MODULES_MULTI_GRAPH_NOTE: &str = "modules reads one graph; pass root";

pub const MODULE_PATH_CHAIN_NOTE: &str =
  "Shortest static IMPORTS chain. A direct import is a chain of one step.";

pub const MODULE_PATH_SAME_NOTE: &str = "These names collapse to the same module.";

pub const MODULE_PATH_NONE_NOTE: &str = "No static IMPORTS chain joins these modules.";

pub const MODULE_PATH_MISSING_NOTE: &str = "One of the names was not found.";

pub const MODULE_PATH_AMBIGUOUS_NOTE: &str =
  "One of the names matches more than one node. Pass an id.";

pub const MODULE_PATH_MULTI_GRAPH_NOTE: &str = "module path reads one graph; pass root";

pub const DEFAULT_PATH_HOPS: usize = 8;
pub const MAX_PATH_HOPS: usize = 12;
/// Visited-node budget for one shortest-path search.
pub const DEFAULT_PATH_NODES: usize = 5_000;

pub const PATH_CHAIN_NOTE: &str =
  "Статическая цепочка по проиндексированным рёбрам; выбран кратчайший путь по числу шагов.";
pub const PATH_SAME_NOTE: &str = "Это один и тот же узел.";
pub const PATH_NO_PATH_NOTE: &str =
  "Путь по выбранным рёбрам не найден в проиндексированной части графа. Это не доказательство отсутствия связи.";
pub const PATH_MISSING_NOTE: &str = "Один из узлов не найден в графе. Уточните имя через find.";
pub const PATH_AMBIGUOUS_NOTE: &str = "Имя совпало с несколькими узлами. Передайте точный id.";
pub const PATH_BUDGET_NOTE: &str =
  "Поиск остановлен на лимите узлов; в непросмотренной части путь может быть.";
pub const PATH_MAX_HOPS_NOTE: &str =
  "Поиск остановлен на лимите шагов; путь длиннее не проверялся.";

pub const PATH_MISSING_NEXT_STEP: &str = "Уточните имя через find или передайте точный id узла.";
pub const PATH_AMBIGUOUS_NEXT_STEP: &str = "Передайте точный id одного из кандидатов.";
pub const PATH_NO_PATH_NEXT_STEP: &str =
  "Проверьте --kinds и --direction; связь может быть вне проиндексированной части графа.";
pub const PATH_BUDGET_NEXT_STEP: &str = "Сузьте --kinds или начните поиск с более близкого узла.";
pub const PATH_MAX_HOPS_NEXT_STEP: &str = "Увеличьте --path-hops (до 12) или сузьте --kinds.";
pub const PATH_MULTI_GRAPH_NOTE: &str = "path reads one graph; pass one --config or root";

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

/// How `find` matched the query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FindMode {
  /// Exact name/id first; fall back to substring matching when nothing matches.
  #[default]
  Auto,
  /// Exact id, name, or last qualifier (`::`, `#`, `.method`) only.
  Exact,
  /// Substring match on id and name.
  Contains,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FindResponse {
  pub query: String,
  /// `ok`, `not_found`, or `partial`.
  pub status: String,
  /// `exact`, `contains`, or `none`.
  pub matched_by: String,
  pub partial: bool,
  /// Number of nodes that match the query before the limit.
  pub total: usize,
  /// `total - matches.len()`; how many matches were cut by the limit.
  pub omitted: usize,
  pub matches: Vec<NodeRef>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub next_step: Option<String>,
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
  /// Modules outside this pkg, crate, or mod that IMPORT it (a page of `limit` after skipping `offset`).
  pub imported_by: Vec<NodeRef>,
  /// Distinct importers before `offset`/`limit`; larger than `offset + imported_by.len()` means more pages remain.
  pub imported_by_total: usize,
  /// Pkgs and modules this origin IMPORTs that sit outside it (a page of `limit` after `offset`).
  pub imports: Vec<NodeRef>,
  /// Distinct outgoing imports before `offset`/`limit`.
  pub imports_total: usize,
  /// How many entries were skipped in both lists.
  pub offset: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SymbolResponse {
  pub symbol: String,
  /// `ok`, `not_found`, `ambiguous`, `no_edges`, or `unlinked`.
  pub status: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub resolved_id: Option<String>,
  pub partial: bool,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub candidates: Vec<NodeRef>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub next_step: Option<String>,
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
  /// Phase/extractor timings of the last `index`, omitted before the first run.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub last_index: Option<IndexTimings>,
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
  /// Omitted for multi-graph stats: one value would be misleading.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub last_index: Option<IndexTimings>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct CoverageSummary {
  pub route_without_handles: usize,
  pub table_without_reads_writes: usize,
  pub ch_table_without_reads_writes: usize,
  pub collection_without_reads_writes: usize,
  pub gql_without_resolves: usize,
  /// Client GraphQL documents (`gql` tags in an Apollo/urql/codegen app).
  /// They have no resolvers by construction and must not be counted as holes.
  #[serde(default, skip_serializing_if = "is_zero")]
  pub client_operations: usize,
  /// Holes in test files/specs hidden by the default policy.
  #[serde(default, skip_serializing_if = "is_zero")]
  pub test_holes_excluded: usize,
  pub total_holes: usize,
}

fn is_zero(value: &usize) -> bool {
  *value == 0
}

impl CoverageSummary {
  pub fn add(&mut self, other: &CoverageSummary) {
    self.route_without_handles += other.route_without_handles;
    self.table_without_reads_writes += other.table_without_reads_writes;
    self.ch_table_without_reads_writes += other.ch_table_without_reads_writes;
    self.collection_without_reads_writes += other.collection_without_reads_writes;
    self.gql_without_resolves += other.gql_without_resolves;
    self.client_operations += other.client_operations;
    self.test_holes_excluded += other.test_holes_excluded;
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
  /// Neighbors the walk saw past `limit` and did not return.
  pub omitted_by_limit: usize,
}

/// One static strongly connected component.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Cycle {
  pub nodes: Vec<NodeRef>,
  pub edges: Vec<SubgraphEdgeRef>,
  pub recursive: bool,
}

/// `CALLS` or `IMPORTS` cycles in one graph.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CyclesResponse {
  pub kind: String,
  pub cycles: Vec<Cycle>,
  pub omitted_by_limit: usize,
  pub note: String,
}

/// One `fn` ranked by static `CALLS` degree.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Hub {
  pub id: String,
  pub kind: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub name: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub path: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub line: Option<u32>,
  pub degree: usize,
}

/// Incoming and outgoing `CALLS` hubs in one graph. Lists are at most 20.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HubsResponse {
  pub most_called: Vec<Hub>,
  pub calls_most: Vec<Hub>,
  pub note: String,
}

/// IMPORTS collapsed to modules. Not every module in the repository.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ModulesResponse {
  pub nodes: Vec<NodeRef>,
  pub edges: Vec<SubgraphEdgeRef>,
  pub omitted_by_limit: usize,
  pub note: String,
}

/// Shortest collapsed IMPORTS chain between two symbols.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ModulePathResponse {
  pub nodes: Vec<NodeRef>,
  pub edges: Vec<SubgraphEdgeRef>,
  /// `chain`, `same`, `none`, `missing`, or `ambiguous`.
  pub status: String,
  pub note: String,
}

/// Shortest static chain between two nodes across the path edge kinds.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PathResponse {
  pub from: String,
  pub to: String,
  /// `ok` | `same` | `not_found` | `ambiguous` | `limit`.
  pub status: String,
  /// `missing_node` | `no_path` | `budget` | `max_hops`.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub reason: Option<String>,
  pub hops: usize,
  pub direction: String,
  pub max_hops: usize,
  pub edge_kinds: Vec<String>,
  pub nodes: Vec<NodeRef>,
  pub edges: Vec<SubgraphEdgeRef>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub from_id: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub to_id: Option<String>,
  pub searched_nodes: usize,
  pub partial: bool,
  pub note: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub next_step: Option<String>,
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
  /// Machine-readable `unlinked` reason: `no_handler`, `no_resolver`,
  /// `no_data`, `external` (the chain ends at another service, ClickHouse,
  /// blockchain, or outbox — data exists, just not in this repository), or
  /// `test_fixture` (the node is defined in a test file).
  #[serde(skip_serializing_if = "Option::is_none")]
  pub unlinked_kind: Option<String>,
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
    self.find_with_mode(name, limit, FindMode::Auto)
  }

  pub fn find_with_mode(&self, name: &str, limit: usize, mode: FindMode) -> Result<FindResponse> {
    let (matches, total, matched_by) = match mode {
      FindMode::Exact => (
        self.store.find_nodes(name, limit)?,
        self.store.count_matching_nodes(name)?,
        "exact",
      ),
      FindMode::Contains => (
        self.store.find_nodes_contains(name, limit)?,
        self.store.count_matching_nodes_contains(name)?,
        "contains",
      ),
      FindMode::Auto => {
        let exact_total = self.store.count_matching_nodes(name)?;
        if exact_total > 0 {
          (self.store.find_nodes(name, limit)?, exact_total, "exact")
        } else {
          (
            self.store.find_nodes_contains(name, limit)?,
            self.store.count_matching_nodes_contains(name)?,
            "contains",
          )
        }
      }
    };
    let matches: Vec<NodeRef> = matches.into_iter().map(find_node_ref).collect();
    let partial = total > limit;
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
      ("partial", _) => Some("Use a more specific symbol name or exact node id.".to_owned()),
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
    let mut symbol = with_edge_guidance(symbol, callers.is_empty(), "incoming CALLS");
    // A hook/component is used through USES_HOOK/RENDERS, not CALLS. Saying
    // "no callers" hides 50 real usages; point at the edge kind that exists.
    if callers.is_empty() {
      if let Some(id) = symbol.resolved_id.clone() {
        let hooks = self.store.edges_in(&id, "USES_HOOK")?.len();
        let renders = self.store.edges_in(&id, "RENDERS")?.len();
        if hooks + renders > 0 {
          symbol.next_step = Some(format!(
            "No incoming CALLS; {} component(s) use this symbol via USES_HOOK/RENDERS. Run references to list them.",
            hooks + renders
          ));
        }
      }
    }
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
    let symbol = with_edge_guidance(symbol, callees.is_empty(), "outgoing CALLS");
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
    let symbol = with_edge_guidance(
      symbol,
      references.is_empty(),
      "references other than DEFINES",
    );
    Ok(ReferencesResponse { symbol, references })
  }

  pub fn explain(&self, name: &str, limit: usize) -> Result<crate::explain::ExplainResponse> {
    crate::explain::explain_with_store(&self.store, name, limit)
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
      last_index: self.store.last_index_timings()?,
    })
  }

  pub fn coverage(&self, limit: usize) -> Result<CoverageResponse> {
    self.coverage_with_test_policy(limit, false)
  }

  pub fn coverage_including_tests(&self, limit: usize) -> Result<CoverageResponse> {
    self.coverage_with_test_policy(limit, true)
  }

  fn coverage_with_test_policy(
    &self,
    limit: usize,
    include_tests: bool,
  ) -> Result<CoverageResponse> {
    let rows = self.store.coverage_holes()?;
    let client_graph = self.store.is_client_graph();
    let mut summary = CoverageSummary::default();
    let mut holes = Vec::new();
    for (node, missing) in rows {
      if !include_tests && crate::test_paths::is_test_source_path(node.path.as_deref()) {
        summary.test_holes_excluded += 1;
        continue;
      }
      match node.kind.as_str() {
        "route" => summary.route_without_handles += 1,
        "table" => summary.table_without_reads_writes += 1,
        "ch_table" => summary.ch_table_without_reads_writes += 1,
        "collection" => summary.collection_without_reads_writes += 1,
        // Nested operation fields are not operations; the root answers for the
        // pair (ADR-035). A generated CRUD leaf without proof is `no_data` in
        // `route_to_data`, not a new coverage hole.
        "gql" if !crate::graph::is_root_gql_id(&node.id) => continue,
        // A client app has no server resolvers: its operations are not holes.
        "gql" if client_graph => summary.client_operations += 1,
        "gql" => summary.gql_without_resolves += 1,
        _ => {}
      }
      if !(client_graph && node.kind == "gql") {
        holes.push(CoverageHole {
          id: node.id,
          kind: node.kind,
          name: node.name,
          path: node.path,
          missing,
          root: None,
        });
      }
    }
    summary.total_holes = summary.route_without_handles
      + summary.table_without_reads_writes
      + summary.ch_table_without_reads_writes
      + summary.collection_without_reads_writes
      + summary.gql_without_resolves;
    let holes = holes.into_iter().take(limit).collect();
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

  let (nodes, edges, subgraph_partial, omitted_by_limit) = match resolved {
    ResolveResult::Unique(id) => {
      let subgraph = memory.neighbors(&id, depth, edge_kind_filter.as_ref(), limit)?;
      (
        subgraph.nodes.into_iter().map(node_ref).collect(),
        subgraph.edges.into_iter().map(subgraph_edge_ref).collect(),
        subgraph.partial,
        subgraph.omitted,
      )
    }
    _ => (Vec::new(), Vec::new(), false, 0),
  };

  let partial = symbol.partial || subgraph_partial;
  symbol.partial = partial;

  Ok(NeighborsResponse {
    symbol,
    depth,
    edge_kinds: edge_kind_labels,
    nodes,
    edges,
    omitted_by_limit,
  })
}

pub(crate) fn cycles_from_memory(memory: &MemoryGraph, kind: &str, limit: usize) -> CyclesResponse {
  if kind != "CALLS" && kind != "IMPORTS" {
    return CyclesResponse {
      kind: kind.to_owned(),
      cycles: Vec::new(),
      omitted_by_limit: 0,
      note: CYCLES_UNKNOWN_KIND_NOTE.to_owned(),
    };
  }
  let found = memory.cycles(kind, limit);
  CyclesResponse {
    kind: kind.to_owned(),
    cycles: found.cycles.into_iter().map(cycle_from_hit).collect(),
    omitted_by_limit: found.omitted_by_limit,
    note: CYCLES_NOTE.to_owned(),
  }
}

fn cycle_from_hit(hit: CycleHit) -> Cycle {
  Cycle {
    nodes: hit.nodes.into_iter().map(node_ref).collect(),
    edges: hit.edges.into_iter().map(subgraph_edge_ref).collect(),
    recursive: hit.recursive,
  }
}

pub(crate) fn hubs_from_memory(memory: &MemoryGraph) -> HubsResponse {
  let (most_called, calls_most) = memory.hubs();
  HubsResponse {
    most_called: most_called.into_iter().map(hub_from_hit).collect(),
    calls_most: calls_most.into_iter().map(hub_from_hit).collect(),
    note: HUBS_NOTE.to_owned(),
  }
}

pub(crate) fn module_path_from_memory(
  store: &GraphStore,
  memory: &MemoryGraph,
  from: &str,
  to: &str,
) -> Result<ModulePathResponse> {
  let from_resolved = resolve_symbol(store, from)?;
  let to_resolved = resolve_symbol(store, to)?;
  let (from_id, to_id) = match (from_resolved, to_resolved) {
    (ResolveResult::Unique(from_id), ResolveResult::Unique(to_id)) => (from_id, to_id),
    (ResolveResult::NotFound, _) | (_, ResolveResult::NotFound) => {
      return Ok(module_path_status("missing", MODULE_PATH_MISSING_NOTE));
    }
    _ => return Ok(module_path_status("ambiguous", MODULE_PATH_AMBIGUOUS_NOTE)),
  };
  let found = memory.module_import_path(&from_id, &to_id);
  let note = match found.status {
    "chain" => MODULE_PATH_CHAIN_NOTE,
    "same" => MODULE_PATH_SAME_NOTE,
    _ => MODULE_PATH_NONE_NOTE,
  };
  Ok(ModulePathResponse {
    nodes: found.nodes.into_iter().map(node_ref).collect(),
    edges: found.edges.into_iter().map(subgraph_edge_ref).collect(),
    status: found.status.to_owned(),
    note: note.to_owned(),
  })
}

fn module_path_status(status: &str, note: &str) -> ModulePathResponse {
  ModulePathResponse {
    nodes: Vec::new(),
    edges: Vec::new(),
    status: status.to_owned(),
    note: note.to_owned(),
  }
}

/// Shortest path from `from` to `to` over `edge_kinds` (default: everything but `DEFINES`).
///
/// Resolution follows `module_path`: the names are resolved first, and a
/// resolution failure is a response status, not an error.
#[allow(clippy::too_many_arguments)]
pub(crate) fn shortest_path_from_memory(
  store: &GraphStore,
  memory: &MemoryGraph,
  from: &str,
  to: &str,
  edge_kinds: Option<Vec<String>>,
  direction: PathDirection,
  max_hops: usize,
) -> Result<PathResponse> {
  let normalized: Vec<String> = edge_kinds
    .unwrap_or_default()
    .into_iter()
    .map(|kind| kind.trim().to_ascii_uppercase())
    .filter(|kind| !kind.is_empty())
    .collect();
  let kinds = if normalized.is_empty() {
    None
  } else {
    Some(normalized)
  };
  let (kind_labels, kind_filter) = effective_path_kinds(kinds);

  let mut response = PathResponse {
    from: from.to_owned(),
    to: to.to_owned(),
    status: "not_found".to_owned(),
    reason: Some("missing_node".to_owned()),
    hops: 0,
    direction: direction.as_str().to_owned(),
    max_hops,
    edge_kinds: kind_labels,
    nodes: Vec::new(),
    edges: Vec::new(),
    from_id: None,
    to_id: None,
    searched_nodes: 0,
    partial: false,
    note: PATH_MISSING_NOTE.to_owned(),
    next_step: Some(PATH_MISSING_NEXT_STEP.to_owned()),
  };

  let from_resolved = resolve_symbol(store, from)?;
  let to_resolved = resolve_symbol(store, to)?;
  let (from_id, to_id) = match (from_resolved, to_resolved) {
    (ResolveResult::Unique(from_id), ResolveResult::Unique(to_id)) => (from_id, to_id),
    (ResolveResult::NotFound, _) | (_, ResolveResult::NotFound) => return Ok(response),
    _ => {
      response.status = "ambiguous".to_owned();
      response.reason = None;
      response.note = PATH_AMBIGUOUS_NOTE.to_owned();
      response.next_step = Some(PATH_AMBIGUOUS_NEXT_STEP.to_owned());
      return Ok(response);
    }
  };

  if memory.node(&from_id).is_none() || memory.node(&to_id).is_none() {
    return Ok(response);
  }
  response.from_id = Some(from_id.clone());
  response.to_id = Some(to_id.clone());

  let hit = memory.shortest_path(
    &from_id,
    &to_id,
    &kind_filter,
    direction,
    max_hops,
    DEFAULT_PATH_NODES,
  );
  response.searched_nodes = hit.searched_nodes;
  response.nodes = hit.nodes.into_iter().map(node_ref).collect();
  response.edges = hit.edges.into_iter().map(subgraph_edge_ref).collect();
  response.hops = hit.hops;

  let (status, note, next_step, partial) = match hit.status {
    PathStatus::Chain => ("ok", PATH_CHAIN_NOTE, None, false),
    PathStatus::Same => ("same", PATH_SAME_NOTE, None, false),
    PathStatus::NotFound => match hit.reason {
      Some(PathReason::NoPath) => (
        "not_found",
        PATH_NO_PATH_NOTE,
        Some(PATH_NO_PATH_NEXT_STEP),
        false,
      ),
      _ => (
        "not_found",
        PATH_MISSING_NOTE,
        Some(PATH_MISSING_NEXT_STEP),
        false,
      ),
    },
    PathStatus::Limit => match hit.reason {
      Some(PathReason::MaxHops) => (
        "limit",
        PATH_MAX_HOPS_NOTE,
        Some(PATH_MAX_HOPS_NEXT_STEP),
        true,
      ),
      _ => ("limit", PATH_BUDGET_NOTE, Some(PATH_BUDGET_NEXT_STEP), true),
    },
  };
  response.status = status.to_owned();
  response.reason = match status {
    "ok" | "same" => None,
    "not_found" => Some(
      if hit.reason == Some(PathReason::NoPath) {
        "no_path"
      } else {
        "missing_node"
      }
      .to_owned(),
    ),
    "limit" => Some(
      if hit.reason == Some(PathReason::MaxHops) {
        "max_hops"
      } else {
        "budget"
      }
      .to_owned(),
    ),
    _ => None,
  };
  response.note = note.to_owned();
  response.next_step = next_step.map(str::to_owned);
  response.partial = partial;
  Ok(response)
}

pub(crate) fn modules_from_memory(memory: &MemoryGraph, limit: usize) -> ModulesResponse {
  let found: ModuleGraph = memory.module_imports(limit);
  ModulesResponse {
    nodes: found.nodes.into_iter().map(node_ref).collect(),
    edges: found.edges.into_iter().map(subgraph_edge_ref).collect(),
    omitted_by_limit: found.omitted_by_limit,
    note: MODULES_NOTE.to_owned(),
  }
}

fn hub_from_hit(hit: HubHit) -> Hub {
  Hub {
    id: hit.node.id,
    kind: hit.node.kind,
    name: hit.node.name,
    path: hit.node.path,
    line: hit.node.line,
    degree: hit.degree,
  }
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

  let (origin, mut nodes, mut edges, subgraph_partial, omitted_by_limit) = match resolved {
    ResolveResult::Unique(id) => {
      let subgraph = memory.blast_radius(&id, depth, Some(&edge_kind_filter), limit)?;
      (
        Some(id),
        subgraph.nodes.into_iter().map(node_ref).collect::<Vec<_>>(),
        subgraph
          .edges
          .into_iter()
          .map(subgraph_edge_ref)
          .collect::<Vec<_>>(),
        subgraph.partial,
        subgraph.omitted,
      )
    }
    _ => (None, Vec::new(), Vec::new(), false, 0),
  };

  // Specs and `tests/` fixtures share the graph with production code. They are
  // not what "what may be affected" means for a change in a source file, so the
  // default radius hides them; the count stays visible in `summary`.
  let origin_is_test = match &origin {
    Some(id) => store
      .get_node(id)?
      .and_then(|node| node.path)
      .is_some_and(|path| crate::test_paths::is_test_source_path(Some(&path))),
    None => false,
  };
  let mut test_nodes_hidden = 0usize;
  if !origin_is_test {
    let has_production = nodes.iter().any(|node| {
      node
        .path
        .as_deref()
        .is_some_and(|path| !crate::test_paths::is_test_source_path(Some(path)))
    });
    if has_production {
      let test_ids: std::collections::HashSet<String> = nodes
        .iter()
        .filter(|node| {
          node
            .path
            .as_deref()
            .is_some_and(|path| crate::test_paths::is_test_source_path(Some(path)))
        })
        .map(|node| node.id.clone())
        .collect();
      test_nodes_hidden = test_ids.len();
      nodes.retain(|node| !test_ids.contains(&node.id));
      edges.retain(|edge| !test_ids.contains(&edge.src) && !test_ids.contains(&edge.dst));
    }
  }

  let unlinked = match &origin {
    Some(id) => unlinked_reason(store, id)?,
    None => None,
  };
  let partial = symbol.partial || subgraph_partial || unlinked.is_some();
  symbol.partial = partial;
  if let Some(note) = &unlinked {
    symbol.status = "unlinked".to_owned();
    symbol.next_step = Some(format!(
      "The symbol exists, but this path is incomplete: {note} Use references to inspect its known static edges."
    ));
  }
  let summary = impact_summary(nodes.len(), omitted_by_limit, unlinked.as_deref());
  let summary = if test_nodes_hidden > 0 {
    format!("{summary}; test_nodes_hidden: {test_nodes_hidden}")
  } else {
    summary
  };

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

  // `CONTAINS` is an identity hop between a root operation and its fields
  // (ADR-035), not a data edge: it is added for the default walk and whenever
  // the caller asks for it explicitly.
  let keep_contains = edge_kinds.as_ref().is_none_or(|kinds| {
    kinds
      .iter()
      .any(|kind| kind.eq_ignore_ascii_case("CONTAINS"))
  });
  let (edge_kind_labels, edge_kind_filter) = effective_route_to_data_edge_kinds(edge_kinds);
  let resolved = prefer_route_kind(resolve_symbol(store, name)?);
  let mut symbol = symbol_response(name, &resolved);

  let (origin, nodes, edges, subgraph_partial, omitted_by_limit) = match resolved {
    ResolveResult::Unique(id) => {
      let mut subgraph = memory.route_to_data(&id, depth, Some(&edge_kind_filter), limit)?;
      // A root operation is the client contract, but its nested fields are where
      // the data path starts (ADR-035). Follow `CONTAINS` into the root's `gql`
      // descendants so `Query.job` is not `no_data` while `Query.job.list`
      // reads `collection:Job`.
      if crate::graph::is_root_gql_id(&id) {
        let (descendants, mut contains) = gql_root_descendants(store, &id)?;
        for child in descendants {
          let remaining = limit.saturating_sub(subgraph.nodes.len());
          if remaining == 0 {
            subgraph.partial = true;
            subgraph.omitted += 1;
            continue;
          }
          let extra = memory.route_to_data(&child, depth, Some(&edge_kind_filter), remaining)?;
          subgraph = crate::memory::merge_subgraphs(subgraph, extra);
        }
        // A child skipped by the node budget must not leave a dangling
        // `CONTAINS` edge behind: keep only the edges whose child is present.
        let present: std::collections::HashSet<String> =
          subgraph.nodes.iter().map(|node| node.id.clone()).collect();
        contains.retain(|edge| present.contains(&edge.dst));
        if keep_contains && !contains.is_empty() {
          subgraph = crate::memory::merge_subgraphs(
            subgraph,
            crate::memory::NeighborsSubgraph {
              nodes: Vec::new(),
              edges: contains,
              partial: false,
              omitted: 0,
            },
          );
        }
      }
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

  let (unlinked, unlinked_kind) = match &origin {
    Some(id) => match route_unlinked(store, id, &edges, omitted_by_limit > 0)? {
      Some((kind, note)) => (Some(note), Some(kind.to_owned())),
      None => (None, None),
    },
    None => (None, None),
  };
  let partial = symbol.partial || subgraph_partial || unlinked.is_some();
  symbol.partial = partial;
  if let Some(note) = &unlinked {
    symbol.status = "unlinked".to_owned();
    symbol.next_step = Some(format!(
      "The symbol exists, but this path is incomplete: {note} Use references to inspect its known static edges."
    ));
  }

  Ok(RouteToDataResponse {
    symbol,
    origin,
    depth,
    edge_kinds: edge_kind_labels,
    nodes,
    edges,
    omitted_by_limit,
    unlinked,
    unlinked_kind,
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

pub(crate) fn unlinked_reason(store: &GraphStore, id: &str) -> Result<Option<String>> {
  Ok(unlinked_reason_kind(store, id)?.map(|(_, note)| note))
}

/// Reason a data/env/topic node has no useful static edge, with a stable
/// `reason_kind` (`no_reads_writes`, `no_reads`, `no_publishes_consumes`).
pub(crate) fn unlinked_reason_kind(
  store: &GraphStore,
  id: &str,
) -> Result<Option<(&'static str, String)>> {
  let Some(node) = store.get_node(id)? else {
    return Ok(None);
  };
  let incoming = |kind: &str| -> Result<usize> { Ok(store.edges_in(id, kind)?.len()) };
  Ok(match node.kind.as_str() {
    "column" | "table" | "collection" | "ch_table" | "ch_column" | "ch_mv" => {
      if incoming("READS")? + incoming("WRITES")? == 0 {
        Some((
          "no_reads_writes",
          "no static READS or WRITES on this node. Dynamic SQL, ident, and ORM calls are not in the graph."
            .to_owned(),
        ))
      } else {
        None
      }
    }
    "env" => {
      if incoming("READS")? == 0 {
        Some(("no_reads", "no static READS on this env var.".to_owned()))
      } else {
        None
      }
    }
    "topic" | "queue" | "exchange" => {
      if incoming("PUBLISHES")? + incoming("CONSUMES")? == 0 {
        Some((
          "no_publishes_consumes",
          "no static PUBLISHES or CONSUMES on this node.".to_owned(),
        ))
      } else {
        None
      }
    }
    _ => None,
  })
}

/// `gql` descendants of a root operation plus the parent → child `CONTAINS`
/// edges that connect them (ADR-035). Depth is bounded: the id grammar allows at
/// most two containers under a root.
fn gql_root_descendants(
  store: &GraphStore,
  id: &str,
) -> Result<(Vec<String>, Vec<crate::memory::SubgraphEdge>)> {
  let mut children = Vec::new();
  let mut edges = Vec::new();
  let mut queue = std::collections::VecDeque::from([(id.to_owned(), 0usize)]);
  while let Some((parent, depth)) = queue.pop_front() {
    if depth >= 3 {
      continue;
    }
    for (edge, child) in store.edges_out(&parent, "CONTAINS")? {
      if child.kind != "gql" {
        continue;
      }
      edges.push(crate::memory::SubgraphEdge {
        src: edge.src.clone(),
        dst: edge.dst.clone(),
        kind: edge.kind.clone(),
        confidence: edge.confidence,
        source_extractor: edge.source_extractor.clone(),
        source_path: edge.source_path.clone(),
        source_line: edge.source_line,
      });
      if !children.contains(&child.id) {
        children.push(child.id.clone());
        queue.push_back((child.id, depth + 1));
      }
    }
  }
  Ok((children, edges))
}

fn route_unlinked(
  store: &GraphStore,
  id: &str,
  edges: &[SubgraphEdgeRef],
  truncated: bool,
) -> Result<Option<(&'static str, String)>> {
  let Some(node) = store.get_node(id)? else {
    return Ok(None);
  };
  // Fixtures from `*.spec.*`/`tests/` register real-looking routes with dummy
  // handlers. Saying "no data" there is noise: coverage already hides these
  // holes, so name the reason instead.
  if crate::test_paths::is_test_source_path(node.path.as_deref()) {
    return Ok(Some((
      "test_fixture",
      format!(
        "defined in a test file (`{}`); its routes/handlers are fixtures, not production paths.",
        node.path.as_deref().unwrap_or("?")
      ),
    )));
  }
  let outgoing = |kind: &str| -> Result<usize> { Ok(store.edges_out(id, kind)?.len()) };
  if node.kind == "route" && outgoing("HANDLES")? == 0 {
    return Ok(Some(("no_handler", UNLINKED_NO_HANDLER.to_owned())));
  }
  // Only the root operation needs RESOLVES; a nested field may reach data
  // directly (P-38) or be `no_data` (ADR-035).
  if node.kind == "gql" && crate::graph::is_root_gql_id(id) && outgoing("RESOLVES")? == 0 {
    return Ok(Some(("no_resolver", UNLINKED_NO_RESOLVER.to_owned())));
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
    return Ok(None);
  }
  // A chain that ends at a client for another service (auth service, orgs2,
  // blockchain, ClickHouse, outbox) is not a lost edge: the data is outside
  // this repository. Say that instead of the vague `no_data`.
  if let Some((label, id)) = external_boundary(store, edges)? {
    return Ok(Some((
      "external",
      format!(
        "no local data: the static chain ends at the {label} boundary `{id}`. The data lives outside this repository, so READS/WRITES cannot appear here."
      ),
    )));
  }
  Ok(Some((
    "no_data",
    "no static READS, WRITES, PUBLISHES, or CONSUMES on this path. That is not proof the route touches no data."
      .to_owned(),
  )))
}

/// First remote/out-of-repo boundary reached by the walk, in stable order.
/// Markers are path/id based because these clients are named differently in
/// every repository (`AuthServiceClient`, `Orgs2Service`, `createClient`, …).
fn external_boundary(
  store: &GraphStore,
  edges: &[SubgraphEdgeRef],
) -> Result<Option<(&'static str, String)>> {
  let mut candidates: Vec<&str> = edges.iter().map(|edge| edge.dst.as_str()).collect();
  candidates.sort_unstable();
  candidates.dedup();
  for id in candidates {
    if id.starts_with("http_call:") {
      return Ok(Some(("HTTP API", id.to_owned())));
    }
    let Some(node) = store.get_node(id)? else {
      continue;
    };
    let path = node.path.as_deref().unwrap_or("");
    let label = if path.contains("services/clients/") {
      "remote service client"
    } else if path.contains("services/external/") || path.contains("/external/") {
      "external service"
    } else if path.contains("blockchain") {
      "blockchain"
    } else if path.contains("clickhouse") || id.contains("ChDbQuery") {
      "ClickHouse"
    } else if path.contains("outbox") {
      "outbox"
    } else {
      continue;
    };
    return Ok(Some((label, id.to_owned())));
  }
  Ok(None)
}

pub(crate) fn resolve_symbol(store: &GraphStore, name: &str) -> Result<ResolveResult> {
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

/// A synthetic inline route handler has the same display name as its route
/// (`fn:...#PATCH /:id` / `route:PATCH /:id`). `route_to_data` is asked about
/// routes, so prefer the route/gql candidate instead of forcing the caller to
/// pass a full id.
fn prefer_route_kind(resolved: ResolveResult) -> ResolveResult {
  let ResolveResult::Ambiguous(nodes) = resolved else {
    return resolved;
  };
  let routes: Vec<Node> = nodes
    .iter()
    .filter(|n| matches!(n.kind.as_str(), "route" | "gql"))
    .cloned()
    .collect();
  match routes.len() {
    1 => ResolveResult::Unique(routes[0].id.clone()),
    0 => ResolveResult::Ambiguous(nodes),
    _ => ResolveResult::Ambiguous(routes),
  }
}

pub(crate) fn symbol_response(name: &str, resolved: &ResolveResult) -> SymbolResponse {
  match resolved {
    ResolveResult::Unique(id) => SymbolResponse {
      symbol: name.to_owned(),
      status: "ok".to_owned(),
      resolved_id: Some(id.clone()),
      partial: false,
      candidates: Vec::new(),
      next_step: None,
    },
    ResolveResult::NotFound => SymbolResponse {
      symbol: name.to_owned(),
      status: "not_found".to_owned(),
      resolved_id: None,
      partial: false,
      candidates: Vec::new(),
      next_step: Some(
        "Run find with the exact node id or a shorter case-sensitive symbol name; check stats if the index may be stale."
          .to_owned(),
      ),
    },
    ResolveResult::Ambiguous(nodes) => SymbolResponse {
      symbol: name.to_owned(),
      status: "ambiguous".to_owned(),
      resolved_id: None,
      partial: true,
      candidates: nodes.iter().cloned().map(node_ref).collect(),
      next_step: Some("Repeat the request with one candidate id.".to_owned()),
    },
  }
}

fn with_edge_guidance(
  mut symbol: SymbolResponse,
  empty: bool,
  edge_description: &str,
) -> SymbolResponse {
  if empty && symbol.status == "ok" {
    symbol.status = "no_edges".to_owned();
    symbol.next_step = Some(format!(
      "The symbol exists, but no {edge_description} were extracted. Use references to inspect other known static edges; an empty result is not proof that source-level calls do not exist."
    ));
  }
  symbol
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

pub(crate) fn edge_ref(incident: IncidentEdge) -> EdgeRef {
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
  use crate::memory::MemoryGraph;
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
    assert_eq!(by_name.total, 1);
    assert_eq!(by_name.omitted, 0);

    let limited = query.find("helper", 1).unwrap();
    assert_eq!(limited.matches.len(), 1);
    assert_eq!(limited.total, 2);
    assert_eq!(limited.omitted, 1);
    assert!(limited.partial);
    assert_eq!(limited.status, "partial");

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
    assert_eq!(result.status, "ok");
    assert!(!result.partial);

    let missing = query.find("missing", DEFAULT_LIMIT).unwrap();
    assert_eq!(missing.status, "not_found");
    assert!(missing.matches.is_empty());
    assert!(missing.next_step.is_some());

    let _ = fs::remove_file(path);
  }

  #[test]
  fn find_contains_mode_and_auto_fallback() {
    let (path, query) = setup_query();

    let auto = query.find("elpe", DEFAULT_LIMIT).unwrap();
    assert_eq!(auto.matched_by, "contains");
    assert_eq!(auto.status, "ok");
    assert_eq!(auto.matches.len(), 2);

    let forced = query
      .find_with_mode("helper", DEFAULT_LIMIT, FindMode::Contains)
      .unwrap();
    assert_eq!(forced.matched_by, "contains");
    assert_eq!(forced.matches.len(), 2);

    let exact = query
      .find_with_mode("helper", DEFAULT_LIMIT, FindMode::Exact)
      .unwrap();
    assert_eq!(exact.matched_by, "exact");
    assert_eq!(exact.matches.len(), 2);

    let missing = query
      .find_with_mode("nope", DEFAULT_LIMIT, FindMode::Contains)
      .unwrap();
    assert_eq!(missing.status, "not_found");
    assert!(missing.matches.is_empty());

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

    let leaf = query.callees("b", DEFAULT_LIMIT).unwrap();
    assert_eq!(leaf.symbol.status, "no_edges");
    assert!(leaf.symbol.next_step.is_some());

    let _ = fs::remove_file(path);
  }

  #[test]
  fn ambiguous_symbol_returns_candidates_without_edges() {
    let (path, query) = setup_query();

    let callers = query.callers("helper", DEFAULT_LIMIT).unwrap();
    assert!(callers.symbol.partial);
    assert_eq!(callers.symbol.status, "ambiguous");
    assert!(callers.symbol.next_step.is_some());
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
    assert_eq!(result.omitted_by_limit, 0);
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["omitted_by_limit"], 0);

    let _ = fs::remove_file(path);
  }

  #[test]
  fn neighbors_omitted_by_limit_counts_dropped_nodes() {
    let (path, query) = setup_query();

    let result = query.neighbors("a", 1, None, 1).unwrap();
    assert_eq!(result.nodes.len(), 1);
    assert_eq!(result.omitted_by_limit, 1);
    assert!(result.symbol.partial);
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["omitted_by_limit"], 1);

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
    assert_eq!(result.unlinked_kind.as_deref(), Some("no_handler"));
    let note = result.unlinked.expect("unlinked");
    assert!(note.contains("no HANDLES"));
    assert!(!note.to_lowercase().contains("safe"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn route_to_data_gql_without_resolver_is_no_resolver() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![Node {
            id: "gql:Query.dashboard".to_owned(),
            kind: "gql".to_owned(),
            name: Some("Query.dashboard".to_owned()),
            path: Some("src/schema/index.ts".to_owned()),
            line: None,
          }],
          edges: vec![],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let result = query
      .route_to_data("gql:Query.dashboard", 2, None, DEFAULT_LIMIT)
      .unwrap();
    assert!(result.symbol.partial);
    assert_eq!(result.unlinked_kind.as_deref(), Some("no_resolver"));
    let note = result.unlinked.expect("unlinked");
    assert!(note.contains("no RESOLVES"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn route_to_data_root_gql_follows_children_to_data() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    let gql = |id: &str| Node {
      id: id.to_owned(),
      kind: "gql".to_owned(),
      name: Some(id.trim_start_matches("gql:").to_owned()),
      path: Some("src/schema/queries/job.ts".to_owned()),
      line: None,
    };
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            gql("gql:Query.job"),
            gql("gql:Query.job.list"),
            Node {
              id: "collection:Job".to_owned(),
              kind: "collection".to_owned(),
              name: Some("Job".to_owned()),
              path: Some("src/models/Job.ts".to_owned()),
              line: None,
            },
            Node {
              id: "fn:src/schema/queries/job.ts#commonResolve".to_owned(),
              kind: "fn".to_owned(),
              name: Some("commonResolve".to_owned()),
              path: Some("src/schema/queries/job.ts".to_owned()),
              line: None,
            },
            Node {
              id: "fn:src/services/JobService.ts#JobService.list".to_owned(),
              kind: "fn".to_owned(),
              name: Some("JobService.list".to_owned()),
              path: Some("src/services/JobService.ts".to_owned()),
              line: None,
            },
          ],
          edges: vec![
            Edge::new(
              "gql:Query.job",
              "fn:src/schema/queries/job.ts#commonResolve",
              "RESOLVES",
              0.9,
            ),
            Edge::new("gql:Query.job", "gql:Query.job.list", "CONTAINS", 0.9),
            Edge::new("gql:Query.job.list", "collection:Job", "READS", 0.85),
            Edge::new(
              "gql:Query.job.list",
              "fn:src/services/JobService.ts#JobService.list",
              "RESOLVES",
              0.85,
            ),
          ],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let result = query
      .route_to_data("gql:Query.job", 3, None, DEFAULT_LIMIT)
      .unwrap();
    assert_eq!(result.symbol.status, "ok");
    assert!(result.unlinked.is_none(), "{:?}", result.unlinked);
    let ids: Vec<&str> = result.nodes.iter().map(|node| node.id.as_str()).collect();
    assert!(ids.contains(&"gql:Query.job.list"), "{ids:?}");
    assert!(ids.contains(&"collection:Job"), "{ids:?}");
    let edges: Vec<(&str, &str)> = result
      .edges
      .iter()
      .map(|edge| (edge.kind.as_str(), edge.dst.as_str()))
      .collect();
    assert!(
      edges.contains(&("CONTAINS", "gql:Query.job.list")),
      "{edges:?}"
    );
    assert!(edges.contains(&("READS", "collection:Job")), "{edges:?}");

    // A child skipped by the node budget leaves no dangling CONTAINS edge.
    let small = query.route_to_data("gql:Query.job", 3, None, 3).unwrap();
    let ids: std::collections::HashSet<&str> =
      small.nodes.iter().map(|node| node.id.as_str()).collect();
    assert!(small.nodes.len() <= 3, "{:?}", small.nodes);
    assert!(
      small
        .edges
        .iter()
        .all(|edge| ids.contains(edge.src.as_str()) && ids.contains(edge.dst.as_str())),
      "edge to a node outside the subgraph: {:?}",
      small.edges
    );

    // An explicit edge-kind filter is not bypassed by the CONTAINS hop.
    let reads = query
      .route_to_data(
        "gql:Query.job",
        3,
        Some(vec!["READS".to_owned()]),
        DEFAULT_LIMIT,
      )
      .unwrap();
    assert!(
      reads.edges.iter().all(|edge| edge.kind == "READS"),
      "{:?}",
      reads.edges
    );
    assert!(
      reads.edges.iter().any(|edge| edge.dst == "collection:Job"),
      "no READS on the subset"
    );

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
    assert_eq!(result.unlinked_kind.as_deref(), Some("no_data"));
    let note = result.unlinked.expect("unlinked");
    assert!(note.contains("not proof the route touches no data"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn route_to_data_test_fixture_route_is_not_no_data() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            Node {
              id: "route:GET /open".to_owned(),
              kind: "route".to_owned(),
              name: Some("GET /open".to_owned()),
              path: Some("src/routes/permissions.spec.js".to_owned()),
              line: Some(18),
            },
            Node {
              id: "fn:src/routes/permissions.spec.js::handler".to_owned(),
              kind: "fn".to_owned(),
              name: Some("handler".to_owned()),
              path: Some("src/routes/permissions.spec.js".to_owned()),
              line: Some(17),
            },
          ],
          edges: vec![Edge::new(
            "route:GET /open",
            "fn:src/routes/permissions.spec.js::handler",
            "HANDLES",
            0.9,
          )],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let result = query
      .route_to_data("route:GET /open", 2, None, DEFAULT_LIMIT)
      .unwrap();
    assert_eq!(result.unlinked_kind.as_deref(), Some("test_fixture"));
    let note = result.unlinked.expect("unlinked");
    assert!(note.contains("test file"), "{note}");

    let _ = fs::remove_file(path);
  }

  #[test]
  fn route_to_data_external_client_is_external_not_no_data() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            Node {
              id: "gql:Query.roles".to_owned(),
              kind: "gql".to_owned(),
              name: Some("Query.roles".to_owned()),
              path: Some("src/schema/role.js".to_owned()),
              line: None,
            },
            Node {
              id: "fn:src/schema/role.js#roles.resolve".to_owned(),
              kind: "fn".to_owned(),
              name: Some("roles.resolve".to_owned()),
              path: Some("src/schema/role.js".to_owned()),
              line: None,
            },
            Node {
              id: "fn:src/common/services/clients/auth-client.ts#AuthClient.getRoles".to_owned(),
              kind: "fn".to_owned(),
              name: Some("AuthClient.getRoles".to_owned()),
              path: Some("src/common/services/clients/auth-client.ts".to_owned()),
              line: None,
            },
          ],
          edges: vec![
            Edge::new(
              "gql:Query.roles",
              "fn:src/schema/role.js#roles.resolve",
              "RESOLVES",
              0.9,
            ),
            Edge::new(
              "fn:src/schema/role.js#roles.resolve",
              "fn:src/common/services/clients/auth-client.ts#AuthClient.getRoles",
              "CALLS",
              0.9,
            ),
          ],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let result = query
      .route_to_data("gql:Query.roles", 2, None, DEFAULT_LIMIT)
      .unwrap();
    assert_eq!(result.unlinked_kind.as_deref(), Some("external"));
    let note = result.unlinked.expect("unlinked");
    assert!(note.contains("remote service client"), "{note}");
    assert!(note.contains("auth-client.ts"), "{note}");

    let _ = fs::remove_file(path);
  }

  #[test]
  fn route_to_data_short_name_prefers_route_over_inline_fn() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            Node {
              id: "route:PATCH /:id".to_owned(),
              kind: "route".to_owned(),
              name: Some("PATCH /:id".to_owned()),
              path: Some("src/routes/x.ts".to_owned()),
              line: Some(4),
            },
            Node {
              id: "fn:src/routes/x.ts#PATCH /:id".to_owned(),
              kind: "fn".to_owned(),
              name: Some("PATCH /:id".to_owned()),
              path: Some("src/routes/x.ts".to_owned()),
              line: Some(4),
            },
          ],
          edges: vec![Edge::new(
            "route:PATCH /:id",
            "fn:src/routes/x.ts#PATCH /:id",
            "HANDLES",
            0.9,
          )],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let result = query
      .route_to_data("PATCH /:id", 2, None, DEFAULT_LIMIT)
      .unwrap();
    assert_eq!(
      result.symbol.resolved_id.as_deref(),
      Some("route:PATCH /:id")
    );
    assert_ne!(result.symbol.status, "ambiguous");
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "fn:src/routes/x.ts#PATCH /:id"));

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

  fn bare_node(id: &str, kind: &str) -> Node {
    Node {
      id: id.to_owned(),
      kind: kind.to_owned(),
      name: None,
      path: None,
      line: None,
    }
  }

  fn calls_edge(src: &str, dst: &str) -> Edge {
    Edge::new(src, dst, "CALLS", 0.9)
  }

  #[test]
  fn calls_cycles_keep_loop_and_recursion() {
    let mut recursion = Edge::new("fn:d", "fn:d", "CALLS", 1.0);
    recursion.source_extractor = Some("rust".to_owned());
    recursion.source_path = Some("src/lib.rs".to_owned());
    recursion.source_line = Some(12);
    let graph = MemoryGraph::from_parts(
      vec![
        bare_node("fn:a", "fn"),
        bare_node("fn:b", "fn"),
        bare_node("fn:c", "fn"),
        bare_node("fn:d", "fn"),
        bare_node("fn:e", "fn"),
        bare_node("fn:f", "fn"),
        bare_node("component:x", "component"),
        bare_node("component:y", "component"),
      ],
      vec![
        calls_edge("fn:a", "fn:b"),
        calls_edge("fn:b", "fn:c"),
        calls_edge("fn:c", "fn:a"),
        recursion,
        calls_edge("fn:e", "fn:f"),
        calls_edge("component:x", "component:y"),
        calls_edge("component:y", "component:x"),
      ],
    );

    let result = cycles_from_memory(&graph, "CALLS", 10);
    assert_eq!(result.kind, "CALLS");
    assert_eq!(result.note, CYCLES_NOTE);
    assert_eq!(result.omitted_by_limit, 0);
    assert_eq!(result.cycles.len(), 2);

    let abc = &result.cycles[0];
    assert!(!abc.recursive);
    let abc_ids: Vec<_> = abc.nodes.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(abc_ids, vec!["fn:a", "fn:b", "fn:c"]);
    assert_eq!(abc.edges.len(), 3);
    assert!(abc
      .edges
      .iter()
      .any(|edge| edge.src == "fn:a" && edge.dst == "fn:b"));
    assert!(abc
      .edges
      .iter()
      .any(|edge| edge.src == "fn:b" && edge.dst == "fn:c"));
    assert!(abc
      .edges
      .iter()
      .any(|edge| edge.src == "fn:c" && edge.dst == "fn:a"));

    let recursive = &result.cycles[1];
    assert!(recursive.recursive);
    assert_eq!(recursive.nodes.len(), 1);
    assert_eq!(recursive.nodes[0].id, "fn:d");
    assert_eq!(recursive.edges.len(), 1);
    assert_eq!(recursive.edges[0].src, "fn:d");
    assert_eq!(recursive.edges[0].dst, "fn:d");
    assert_eq!(recursive.edges[0].kind, "CALLS");
    assert_eq!(recursive.edges[0].confidence, 1.0);
    let provenance = recursive.edges[0].provenance.as_ref().unwrap();
    assert_eq!(provenance.extractor, "rust");
    assert_eq!(provenance.file.as_deref(), Some("src/lib.rs"));
    assert_eq!(provenance.line, Some(12));

    let present: Vec<_> = result
      .cycles
      .iter()
      .flat_map(|cycle| cycle.nodes.iter().map(|node| node.id.as_str()))
      .collect();
    assert!(!present.contains(&"fn:e"));
    assert!(!present.contains(&"fn:f"));
    assert!(!present.contains(&"component:x"));
    assert!(!present.contains(&"component:y"));
  }

  #[test]
  fn imports_cycles_collapse_to_modules() {
    let graph = MemoryGraph::from_parts(
      vec![
        Node {
          id: "mod:a".to_owned(),
          kind: "mod".to_owned(),
          name: Some("a".to_owned()),
          path: Some("src/a.rs".to_owned()),
          line: Some(1),
        },
        Node {
          id: "mod:b".to_owned(),
          kind: "mod".to_owned(),
          name: Some("b".to_owned()),
          path: Some("src/b.rs".to_owned()),
          line: Some(2),
        },
        bare_node("fn:a::handler", "fn"),
      ],
      vec![
        Edge::new("mod:a", "mod:b", "IMPORTS", 0.9),
        Edge::new("mod:b", "mod:a", "IMPORTS", 0.8),
        Edge::new("mod:a", "fn:a::handler", "IMPORTS", 0.7),
      ],
    );

    let result = cycles_from_memory(&graph, "IMPORTS", 10);
    assert_eq!(result.kind, "IMPORTS");
    assert_eq!(result.note, CYCLES_NOTE);
    assert_eq!(result.omitted_by_limit, 0);
    assert_eq!(result.cycles.len(), 1);
    let cycle = &result.cycles[0];
    assert!(!cycle.recursive);
    assert_eq!(cycle.nodes.len(), 2);
    assert_eq!(cycle.nodes[0].id, "mod:a");
    assert_eq!(cycle.nodes[0].kind, "mod");
    assert_eq!(cycle.nodes[0].name.as_deref(), Some("a"));
    assert_eq!(cycle.nodes[0].path.as_deref(), Some("src/a.rs"));
    assert_eq!(cycle.nodes[0].line, Some(1));
    assert_eq!(cycle.nodes[1].id, "mod:b");
    assert_eq!(cycle.edges.len(), 2);
    assert!(cycle.edges.iter().all(|edge| edge.provenance.is_none()));
    assert!(cycle.edges.iter().all(|edge| edge.src != edge.dst));
    assert!(cycle
      .edges
      .iter()
      .any(|edge| edge.src == "mod:a" && edge.dst == "mod:b" && edge.confidence == 0.9));
    assert!(cycle
      .edges
      .iter()
      .any(|edge| edge.src == "mod:b" && edge.dst == "mod:a" && edge.confidence == 0.8));
    assert!(cycle.nodes.iter().all(|node| node.id != "fn:a::handler"));
  }

  #[test]
  fn calls_cycles_limit_omits_components() {
    let graph = MemoryGraph::from_parts(
      vec![
        bare_node("fn:m::a", "fn"),
        bare_node("fn:m::b", "fn"),
        bare_node("fn:m::c", "fn"),
        bare_node("fn:m::d", "fn"),
      ],
      vec![
        calls_edge("fn:m::a", "fn:m::b"),
        calls_edge("fn:m::b", "fn:m::a"),
        calls_edge("fn:m::c", "fn:m::d"),
        calls_edge("fn:m::d", "fn:m::c"),
      ],
    );

    let result = cycles_from_memory(&graph, "CALLS", 1);
    assert_eq!(result.omitted_by_limit, 1);
    assert_eq!(result.cycles.len(), 1);
    let ids: Vec<_> = result.cycles[0]
      .nodes
      .iter()
      .map(|node| node.id.as_str())
      .collect();
    assert_eq!(ids, vec!["fn:m::a", "fn:m::b"]);
    assert!(!result.cycles[0].recursive);
  }

  #[test]
  fn imports_cycles_collapse_unstored_modules() {
    let graph = MemoryGraph::from_parts(
      vec![
        bare_node("fn:server::routes::create_user", "fn"),
        bare_node("fn:server::routes::other", "fn"),
        bare_node("fn:server::db::load", "fn"),
        bare_node("fn:web/src/api/users.ts#createUser", "fn"),
        bare_node("fn:web/src/api/db.ts#load", "fn"),
      ],
      vec![
        Edge::new(
          "fn:server::routes::create_user",
          "fn:server::db::load",
          "IMPORTS",
          0.9,
        ),
        Edge::new(
          "fn:server::routes::create_user",
          "fn:server::db::load",
          "IMPORTS",
          0.25,
        ),
        Edge::new(
          "fn:server::db::load",
          "fn:server::routes::create_user",
          "IMPORTS",
          0.5,
        ),
        Edge::new(
          "fn:server::routes::create_user",
          "fn:server::routes::other",
          "IMPORTS",
          0.4,
        ),
        Edge::new(
          "fn:web/src/api/users.ts#createUser",
          "fn:web/src/api/db.ts#load",
          "IMPORTS",
          0.8,
        ),
        Edge::new(
          "fn:web/src/api/db.ts#load",
          "fn:web/src/api/users.ts#createUser",
          "IMPORTS",
          0.8,
        ),
      ],
    );

    let result = cycles_from_memory(&graph, "IMPORTS", 10);
    assert_eq!(result.cycles.len(), 2);
    assert!(result.cycles.iter().all(|cycle| !cycle.recursive));

    let server = result
      .cycles
      .iter()
      .find(|cycle| cycle.nodes.iter().any(|node| node.id == "mod:server::db"))
      .unwrap();
    let server_ids: Vec<_> = server.nodes.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(server_ids, vec!["mod:server::db", "mod:server::routes"]);
    assert!(server.nodes.iter().all(|node| {
      node.kind == "mod" && node.name.is_none() && node.path.is_none() && node.line.is_none()
    }));
    assert!(server.edges.iter().all(|edge| edge.provenance.is_none()));
    assert!(server.edges.iter().any(|edge| {
      edge.src == "mod:server::routes" && edge.dst == "mod:server::db" && edge.confidence == 0.25
    }));
    assert_eq!(
      server
        .edges
        .iter()
        .filter(|edge| edge.src == "mod:server::routes" && edge.dst == "mod:server::db")
        .count(),
      1
    );

    let web = result
      .cycles
      .iter()
      .find(|cycle| {
        cycle
          .nodes
          .iter()
          .any(|node| node.id == "mod:web/src/api/users")
      })
      .unwrap();
    let web_ids: Vec<_> = web.nodes.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(web_ids, vec!["mod:web/src/api/db", "mod:web/src/api/users"]);
  }

  #[test]
  fn cycles_unknown_kind_is_empty() {
    let graph = MemoryGraph::from_parts(
      vec![bare_node("fn:a", "fn"), bare_node("fn:b", "fn")],
      vec![calls_edge("fn:a", "fn:b"), calls_edge("fn:b", "fn:a")],
    );

    let result = cycles_from_memory(&graph, "calls", 10);
    assert!(result.cycles.is_empty());
    assert_eq!(result.omitted_by_limit, 0);
    assert_eq!(result.kind, "calls");
    assert_eq!(result.note, CYCLES_UNKNOWN_KIND_NOTE);
  }

  #[test]
  fn modules_keeps_the_import_links_with_the_most_degree() {
    let graph = MemoryGraph::from_parts(
      vec![
        bare_node("mod:a", "mod"),
        bare_node("mod:b", "mod"),
        bare_node("mod:c", "mod"),
        bare_node("mod:d", "mod"),
        bare_node("mod:e", "mod"),
        bare_node("fn:web/src/a.ts#foo", "fn"),
        bare_node("fn:web/src/b.ts#bar", "fn"),
      ],
      vec![
        Edge::new("mod:a", "mod:b", "IMPORTS", 0.9),
        Edge::new("mod:a", "mod:c", "IMPORTS", 0.9),
        Edge::new("mod:b", "mod:c", "IMPORTS", 0.9),
        Edge::new("mod:d", "mod:e", "IMPORTS", 0.9),
        Edge::new("fn:web/src/a.ts#foo", "fn:web/src/b.ts#bar", "IMPORTS", 0.9),
      ],
    );
    let result = modules_from_memory(&graph, 3);
    let ids: Vec<_> = result.nodes.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(ids, vec!["mod:a", "mod:b", "mod:c"]);
    assert!(result
      .edges
      .iter()
      .any(|edge| edge.src == "mod:a" && edge.dst == "mod:b" && edge.kind == "IMPORTS"));
    assert!(!result.edges.iter().any(|edge| edge.src == "mod:d"));
    assert_eq!(result.omitted_by_limit, 4);
    assert_eq!(result.note, MODULES_NOTE);
  }

  #[test]
  fn module_path_is_the_shortest_import_chain() {
    let mut via = Edge::new("mod:a", "mod:b", "IMPORTS", 0.9);
    via.source_path = Some("src/a.rs".to_owned());
    via.source_line = Some(4);
    let graph = MemoryGraph::from_parts(
      vec![
        bare_node("mod:a", "mod"),
        bare_node("mod:b", "mod"),
        bare_node("mod:c", "mod"),
        bare_node("mod:e", "mod"),
      ],
      vec![
        via,
        Edge::new("mod:b", "mod:c", "IMPORTS", 0.9),
        Edge::new("mod:a", "mod:c", "IMPORTS", 0.8),
      ],
    );
    let direct = graph.module_import_path("mod:a", "mod:c");
    assert_eq!(direct.status, "chain");
    assert_eq!(direct.edges.len(), 1);
    assert_eq!(direct.edges[0].dst, "mod:c");
    let same = graph.module_import_path("mod:a", "mod:a");
    assert_eq!(same.status, "same");
    assert!(same.edges.is_empty());
    let missing = graph.module_import_path("mod:a", "mod:e");
    assert_eq!(missing.status, "none");
    assert!(missing.edges.is_empty());
    let stepped = graph.module_import_path("mod:b", "mod:c");
    assert_eq!(stepped.status, "chain");
    assert_eq!(stepped.edges[0].src, "mod:b");
    let with_file = graph.module_import_path("mod:a", "mod:b");
    assert_eq!(with_file.edges[0].source_path.as_deref(), Some("src/a.rs"));
    assert_eq!(with_file.edges[0].source_line, Some(4));
  }

  #[test]
  fn path_response_serde_shape() {
    let response = PathResponse {
      from: "fn:a".to_owned(),
      to: "fn:b".to_owned(),
      status: "ok".to_owned(),
      reason: None,
      hops: 1,
      direction: "out".to_owned(),
      max_hops: DEFAULT_PATH_HOPS,
      edge_kinds: vec!["CALLS".to_owned()],
      nodes: vec![
        node_ref(bare_node("fn:a", "fn")),
        node_ref(bare_node("fn:b", "fn")),
      ],
      edges: vec![SubgraphEdgeRef {
        src: "fn:a".to_owned(),
        dst: "fn:b".to_owned(),
        kind: "CALLS".to_owned(),
        confidence: 0.9,
        provenance: Some(Provenance {
          extractor: "test".to_owned(),
          file: Some("src/a.rs".to_owned()),
          line: Some(4),
        }),
      }],
      from_id: Some("fn:a".to_owned()),
      to_id: Some("fn:b".to_owned()),
      searched_nodes: 2,
      partial: false,
      note: PATH_CHAIN_NOTE.to_owned(),
      next_step: None,
    };
    let json = serde_json::to_value(&response).unwrap();
    assert_eq!(json["status"], "ok");
    assert!(json.get("reason").is_none());
    assert_eq!(json["partial"], false);
    assert_eq!(json["searched_nodes"], 2);
    assert_eq!(json["edges"][0]["kind"], "CALLS");
    assert_eq!(json["edges"][0]["provenance"]["file"], "src/a.rs");
    assert!(json.get("next_step").is_none());
    assert_eq!(json["note"], PATH_CHAIN_NOTE);
  }

  #[test]
  fn hubs_ranks_most_called_by_incoming_calls() {
    let mut called = bare_node("fn:a", "fn");
    called.name = Some("a".to_owned());
    called.path = Some("src/a.rs".to_owned());
    called.line = Some(4);
    let graph = MemoryGraph::from_parts(
      vec![
        called,
        bare_node("fn:b", "fn"),
        bare_node("fn:c", "fn"),
        bare_node("fn:d", "fn"),
        bare_node("fn:e", "fn"),
        bare_node("fn:idle", "fn"),
        bare_node("component:ui", "component"),
      ],
      vec![
        calls_edge("fn:c", "fn:a"),
        calls_edge("fn:d", "fn:a"),
        calls_edge("fn:e", "fn:a"),
        calls_edge("fn:c", "fn:b"),
        calls_edge("component:ui", "fn:a"),
        calls_edge("fn:a", "component:ui"),
      ],
    );

    let result = hubs_from_memory(&graph);
    assert_eq!(result.note, HUBS_NOTE);
    assert_eq!(result.most_called.len(), 2);
    assert_eq!(result.most_called[0].id, "fn:a");
    assert_eq!(result.most_called[0].kind, "fn");
    assert_eq!(result.most_called[0].name.as_deref(), Some("a"));
    assert_eq!(result.most_called[0].path.as_deref(), Some("src/a.rs"));
    assert_eq!(result.most_called[0].line, Some(4));
    assert_eq!(result.most_called[0].degree, 3);
    assert_eq!(result.most_called[1].id, "fn:b");
    assert_eq!(result.most_called[1].degree, 1);
    assert!(result
      .most_called
      .iter()
      .all(|hub| hub.id != "fn:idle" && hub.id != "fn:c" && hub.degree > 0));

    let calls: Vec<_> = result
      .calls_most
      .iter()
      .map(|hub| (hub.id.as_str(), hub.degree))
      .collect();
    assert_eq!(calls, vec![("fn:c", 2), ("fn:d", 1), ("fn:e", 1)]);
  }

  fn gql_node(id: &str, path: &str) -> Node {
    Node {
      id: id.to_owned(),
      kind: "gql".to_owned(),
      name: Some(id.trim_start_matches("gql:").to_owned()),
      path: Some(path.to_owned()),
      line: Some(5),
    }
  }

  #[test]
  fn coverage_counts_root_operations_only() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            gql_node("gql:Query.orphan", "src/schema/queries/orphan.js"),
            gql_node("gql:Query.job.list", "src/schema/queries/job.js"),
          ],
          edges: vec![],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    let coverage = query.coverage(DEFAULT_LIMIT).unwrap();
    assert_eq!(coverage.summary.gql_without_resolves, 1);
    let holes: Vec<_> = coverage.holes.iter().map(|hole| hole.id.as_str()).collect();
    assert_eq!(holes, vec!["gql:Query.orphan"]);

    let _ = fs::remove_file(path);
  }

  #[test]
  fn route_to_data_nested_gql_without_data_is_no_data() {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![gql_node("gql:Query.job.list", "src/schema/queries/job.js")],
          edges: vec![],
        },
        "test",
      )
      .unwrap();
    let query = GraphQuery::open(&path).unwrap();

    // No RESOLVES is normal for a nested field: the reason is `no_data`, not
    // the root-only `no_resolver`.
    let result = query
      .route_to_data("gql:Query.job.list", 2, None, DEFAULT_LIMIT)
      .unwrap();
    assert_eq!(result.unlinked_kind.as_deref(), Some("no_data"));
    assert!(!result.unlinked.unwrap().contains("no RESOLVES"));

    let _ = fs::remove_file(path);
  }
}
