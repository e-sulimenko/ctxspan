use std::sync::{Arc, Mutex};

use anyhow::Result;
use ctxspan_core::{
  MultiGraph, DEFAULT_BLAST_RADIUS_DEPTH, DEFAULT_LIMIT, DEFAULT_NEIGHBORS_DEPTH,
  DEFAULT_ROUTE_TO_DATA_DEPTH, MAX_NEIGHBORS_DEPTH,
};
use rmcp::{
  handler::server::wrapper::Parameters, schemars, tool, tool_handler, tool_router, ServerHandler,
  ServiceExt,
};

#[derive(Clone)]
pub struct CtxspanServer {
  graphs: Arc<Mutex<MultiGraph>>,
}

impl CtxspanServer {
  pub fn new(graphs: MultiGraph) -> Self {
    Self {
      graphs: Arc::new(Mutex::new(graphs)),
    }
  }

  fn with_graphs<T>(&self, f: impl FnOnce(&mut MultiGraph) -> Result<T>) -> Result<T, String> {
    let mut graphs = self
      .graphs
      .lock()
      .map_err(|_| "graph session lock poisoned".to_owned())?;
    graphs.refresh_if_stale().map_err(|e| e.to_string())?;
    f(&mut graphs).map_err(|e| e.to_string())
  }
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct NameParams {
  #[schemars(description = "Symbol name or node id")]
  name: String,
  #[serde(default)]
  #[schemars(
    description = "Optional repo root filter (substring or exact path). Narrows which graph.db to search when several --config are loaded."
  )]
  root: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct NeighborsParams {
  #[schemars(description = "Symbol name or node id")]
  name: String,
  #[serde(default = "default_neighbors_depth")]
  #[schemars(description = "Traversal depth in hops (default 2, max 5)")]
  depth: usize,
  #[serde(default)]
  #[schemars(description = "Edge kind filter (default: all except DEFINES)")]
  edge_kinds: Option<Vec<String>>,
  #[serde(default)]
  #[schemars(
    description = "Optional repo root filter (substring or exact path). Narrows which graph.db to search when several --config are loaded."
  )]
  root: Option<String>,
}

fn default_neighbors_depth() -> usize {
  DEFAULT_NEIGHBORS_DEPTH
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct BlastRadiusParams {
  #[schemars(description = "Symbol name or node id (column, collection, env, fn, …)")]
  name: String,
  #[serde(default = "default_blast_radius_depth")]
  #[schemars(description = "Traversal depth in hops (default 3, max 5)")]
  depth: usize,
  #[serde(default)]
  #[schemars(
    description = "Edge kind filter (default: READS, WRITES, CALLS, HANDLES, RENDERS, USES_HOOK, RESOLVES, PUBLISHES, CONSUMES, BINDS)"
  )]
  edge_kinds: Option<Vec<String>>,
  #[serde(default)]
  #[schemars(
    description = "Optional repo root filter (substring or exact path). Narrows which graph.db to search when several --config are loaded."
  )]
  root: Option<String>,
}

fn default_blast_radius_depth() -> usize {
  DEFAULT_BLAST_RADIUS_DEPTH
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct EnvUsageParams {
  #[schemars(
    description = "Env var name or node id (e.g. JWT_SECRET, env:JWT_SECRET). Names only — never values."
  )]
  name: String,
  #[serde(default)]
  #[schemars(
    description = "Optional repo root filter (substring or exact path). Narrows which graph.db to search when several --config are loaded."
  )]
  root: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct RouteToDataParams {
  #[schemars(
    description = "HTTP route or GraphQL operation (e.g. POST /api/users, gql:Query.users)"
  )]
  name: String,
  #[serde(default = "default_route_to_data_depth")]
  #[schemars(description = "Traversal depth in hops (default 3, max 5)")]
  depth: usize,
  #[serde(default)]
  #[schemars(
    description = "Edge kind filter (default: HANDLES, RESOLVES, CALLS, READS, WRITES, PUBLISHES, CONSUMES)"
  )]
  edge_kinds: Option<Vec<String>>,
  #[serde(default)]
  #[schemars(
    description = "Optional repo root filter (substring or exact path). Narrows which graph.db to search when several --config are loaded."
  )]
  root: Option<String>,
}

fn default_route_to_data_depth() -> usize {
  DEFAULT_ROUTE_TO_DATA_DEPTH
}

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
struct StatsParams {
  #[serde(default)]
  #[schemars(
    description = "Optional repo root filter (substring or exact path). Narrows which graph.db to report when several --config are loaded."
  )]
  root: Option<String>,
}

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
struct CoverageParams {
  #[serde(default)]
  #[schemars(
    description = "Optional repo root filter (substring or exact path). Narrows which graph.db to report when several --config are loaded."
  )]
  root: Option<String>,
}

#[tool_router]
impl CtxspanServer {
  #[tool(
    description = "Find symbols by short name or node id (`fn:crate::foo`, `fn:file#Name`, `component:…#Name`). Short name can match both a Type.method and a free fn; use `fn_role` (`method` | `free`) to tell them apart. With several --config, matches include `root`; optional `root` param filters graphs. Use before callers/callees when the exact id is unknown."
  )]
  fn find(
    &self,
    Parameters(NameParams { name, root }): Parameters<NameParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      let response = graphs.find(&name, DEFAULT_LIMIT, root.as_deref())?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "List functions that CALL this symbol. Each caller includes `confidence` from the CALLS edge. Prefer over text search for call-graph questions (who depends on X?). Optional `root` filters which graph when several --config are loaded."
  )]
  fn callers(
    &self,
    Parameters(NameParams { name, root }): Parameters<NameParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      let response = graphs.callers(&name, DEFAULT_LIMIT, root.as_deref())?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "List functions this symbol CALLS. Each callee includes `confidence` from the CALLS edge. Use to understand what a function does without reading the whole body. Optional `root` filters which graph when several --config are loaded."
  )]
  fn callees(
    &self,
    Parameters(NameParams { name, root }): Parameters<NameParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      let response = graphs.callees(&name, DEFAULT_LIMIT, root.as_deref())?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "List incident edges to/from a symbol (except DEFINES). Use for broader usage than CALLS alone. Optional `root` filters which graph when several --config are loaded."
  )]
  fn references(
    &self,
    Parameters(NameParams { name, root }): Parameters<NameParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      let response = graphs.references(&name, DEFAULT_LIMIT, root.as_deref())?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "BFS subgraph around a symbol (default depth 2). Use for impact analysis and exploring related code. Optional `root` filters which graph when several --config are loaded."
  )]
  fn neighbors(
    &self,
    Parameters(NeighborsParams {
      name,
      depth,
      edge_kinds,
      root,
    }): Parameters<NeighborsParams>,
  ) -> Result<String, String> {
    if depth > MAX_NEIGHBORS_DEPTH {
      return Err(format!(
        "depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}"
      ));
    }
    self.with_graphs(|graphs| {
      let response = graphs.neighbors(&name, depth, edge_kinds, DEFAULT_LIMIT, root.as_deref())?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "Incoming impact subgraph: what may be affected if this node changes (column, collection, env, component, topic, queue). Follows HANDLES/RESOLVES/RENDERS/USES_HOOK/PUBLISHES/CONSUMES/BINDS as well as READS/WRITES/CALLS. Advisory only — never reports safe. Optional `root` filters which graph when several --config are loaded."
  )]
  fn blast_radius(
    &self,
    Parameters(BlastRadiusParams {
      name,
      depth,
      edge_kinds,
      root,
    }): Parameters<BlastRadiusParams>,
  ) -> Result<String, String> {
    if depth > MAX_NEIGHBORS_DEPTH {
      return Err(format!(
        "depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}"
      ));
    }
    self.with_graphs(|graphs| {
      let response =
        graphs.blast_radius(&name, depth, edge_kinds, DEFAULT_LIMIT, root.as_deref())?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "Functions that READ this env var, plus .env.example files that document it. Returns names and paths only — never secret values. For impact of changing the var, use blast_radius. Optional `root` filters which graph when several --config are loaded."
  )]
  fn env_usage(
    &self,
    Parameters(EnvUsageParams { name, root }): Parameters<EnvUsageParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      let response = graphs.env_usage(&name, DEFAULT_LIMIT, root.as_deref())?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "Subgraph from an HTTP route or GraphQL operation: outgoing HANDLES/RESOLVES → handler → CALLS/READS/WRITES/PUBLISHES/CONSUMES, plus incoming CALLS (UI component/hook/fn → route or gql). Prefer over neighbors for route → data. Optional `root` filters which graph when several --config are loaded."
  )]
  fn route_to_data(
    &self,
    Parameters(RouteToDataParams {
      name,
      depth,
      edge_kinds,
      root,
    }): Parameters<RouteToDataParams>,
  ) -> Result<String, String> {
    if depth > MAX_NEIGHBORS_DEPTH {
      return Err(format!(
        "depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}"
      ));
    }
    self.with_graphs(|graphs| {
      let response =
        graphs.route_to_data(&name, depth, edge_kinds, DEFAULT_LIMIT, root.as_deref())?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "Graph size (nodes/edges by kind) plus `indexed_at` (unix seconds, max file_hashes.indexed_at), `index_age_seconds`, `serve_started_at` (unix seconds, first open of this process), and `memory_loaded_at` (unix seconds, last petgraph rebuild). Traversal reloads petgraph after `ctxspan index` without restarting serve; a new ctxspan binary still needs a process restart. With several --config, top-level totals are sums and `graphs` lists each repo (root, config, same stats fields); `indexed_at` is the oldest. Use to verify index ran and whether the graph is stale — do not guess freshness. Optional `root` filters which graph to report."
  )]
  fn stats(
    &self,
    Parameters(StatsParams { root }): Parameters<StatsParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      let response = graphs.stats(root.as_deref())?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "Holes in the graph: route without HANDLES, table/ch_table/collection without incoming READS|WRITES, gql without RESOLVES. Prefer this over guessing from empty blast_radius/neighbors — empty impact is not the same as a failed tool. Optional `root` filters which graph when several --config are loaded."
  )]
  fn coverage(
    &self,
    Parameters(CoverageParams { root }): Parameters<CoverageParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      let response = graphs.coverage(DEFAULT_LIMIT, root.as_deref())?;
      Ok(serde_json::to_string(&response)?)
    })
  }
}

#[tool_handler(
  name = "ctxspan",
  version = "0.1.0",
  instructions = "Code and system knowledge graph (CALLS, IMPORTS, READS, WRITES, HANDLES). Prefer these tools over grep for call-graph and impact. Workflow: find → callers/callees for a function; env_usage for which code reads an env var (names only, never values); route_to_data for HTTP route → handler → data; blast_radius for what may be affected by a column/collection/env change (advisory, never 'safe'); neighbors for a local subgraph; coverage for holes (unhandled routes, unread tables, unresolved gql — prefer over guessing from empty blast_radius); stats to check index. One serve can attach several --config (separate graph.db per repo; node ids are not prefixed). Optional `root` filters by repo path when a name exists in more than one graph. Does not return source snippets — use editor read after locating symbols. Graph is static until ctxspan index; petgraph reload after index is automatic. Restart the MCP process (or Cursor Cmd+Q) after rebuilding the ctxspan binary — Reload in Settings often does not pick up a new binary."
)]
impl ServerHandler for CtxspanServer {}

pub async fn run_stdio(server: CtxspanServer) -> Result<()> {
  use rmcp::transport::stdio;

  let service = server
    .serve(stdio())
    .await
    .map_err(|e| anyhow::anyhow!("serve MCP over stdio: {e}"))?;
  service
    .waiting()
    .await
    .map_err(|e| anyhow::anyhow!("MCP service stopped: {e}"))?;
  Ok(())
}
