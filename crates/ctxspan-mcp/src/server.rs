use std::sync::{Arc, Mutex};

use anyhow::Result;
use ctxspan_core::{
  GraphSession, DEFAULT_BLAST_RADIUS_DEPTH, DEFAULT_LIMIT, DEFAULT_NEIGHBORS_DEPTH,
  DEFAULT_ROUTE_TO_DATA_DEPTH, MAX_NEIGHBORS_DEPTH,
};
use rmcp::{
  handler::server::wrapper::Parameters, schemars, tool, tool_handler, tool_router, ServerHandler,
  ServiceExt,
};

#[derive(Clone)]
pub struct CtxspanServer {
  session: Arc<Mutex<GraphSession>>,
}

impl CtxspanServer {
  pub fn new(session: GraphSession) -> Self {
    Self {
      session: Arc::new(Mutex::new(session)),
    }
  }

  fn with_session<T>(&self, f: impl FnOnce(&GraphSession) -> Result<T>) -> Result<T, String> {
    let session = self
      .session
      .lock()
      .map_err(|_| "graph session lock poisoned".to_owned())?;
    f(&session).map_err(|e| e.to_string())
  }
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct NameParams {
  #[schemars(description = "Symbol name or node id")]
  name: String,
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
    description = "Edge kind filter (default: READS, WRITES, CALLS, HANDLES, RENDERS, USES_HOOK, RESOLVES)"
  )]
  edge_kinds: Option<Vec<String>>,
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
  #[schemars(description = "Edge kind filter (default: HANDLES, RESOLVES, CALLS, READS, WRITES)")]
  edge_kinds: Option<Vec<String>>,
}

fn default_route_to_data_depth() -> usize {
  DEFAULT_ROUTE_TO_DATA_DEPTH
}

#[tool_router]
impl CtxspanServer {
  #[tool(
    description = "Find symbols by short name or node id (`fn:crate::foo`, `fn:file#Name`, `component:…#Name`). Short name can match both a Type.method and a free fn; use `fn_role` (`method` | `free`) to tell them apart. Use before callers/callees when the exact id is unknown."
  )]
  fn find(
    &self,
    Parameters(NameParams { name }): Parameters<NameParams>,
  ) -> Result<String, String> {
    self.with_session(|session| {
      let response = session.find(&name, DEFAULT_LIMIT)?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "List functions that CALL this symbol. Each caller includes `confidence` from the CALLS edge. Prefer over text search for call-graph questions (who depends on X?)."
  )]
  fn callers(
    &self,
    Parameters(NameParams { name }): Parameters<NameParams>,
  ) -> Result<String, String> {
    self.with_session(|session| {
      let response = session.callers(&name, DEFAULT_LIMIT)?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "List functions this symbol CALLS. Each callee includes `confidence` from the CALLS edge. Use to understand what a function does without reading the whole body."
  )]
  fn callees(
    &self,
    Parameters(NameParams { name }): Parameters<NameParams>,
  ) -> Result<String, String> {
    self.with_session(|session| {
      let response = session.callees(&name, DEFAULT_LIMIT)?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "List incident edges to/from a symbol (except DEFINES). Use for broader usage than CALLS alone."
  )]
  fn references(
    &self,
    Parameters(NameParams { name }): Parameters<NameParams>,
  ) -> Result<String, String> {
    self.with_session(|session| {
      let response = session.references(&name, DEFAULT_LIMIT)?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "BFS subgraph around a symbol (default depth 2). Use for impact analysis and exploring related code."
  )]
  fn neighbors(
    &self,
    Parameters(NeighborsParams {
      name,
      depth,
      edge_kinds,
    }): Parameters<NeighborsParams>,
  ) -> Result<String, String> {
    if depth > MAX_NEIGHBORS_DEPTH {
      return Err(format!(
        "depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}"
      ));
    }
    self.with_session(|session| {
      let response = session.neighbors(&name, depth, edge_kinds, DEFAULT_LIMIT)?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "Incoming impact subgraph: what may be affected if this node changes (column, collection, env, component). Follows HANDLES/RESOLVES/RENDERS/USES_HOOK as well as READS/WRITES/CALLS. Advisory only — never reports safe."
  )]
  fn blast_radius(
    &self,
    Parameters(BlastRadiusParams {
      name,
      depth,
      edge_kinds,
    }): Parameters<BlastRadiusParams>,
  ) -> Result<String, String> {
    if depth > MAX_NEIGHBORS_DEPTH {
      return Err(format!(
        "depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}"
      ));
    }
    self.with_session(|session| {
      let response = session.blast_radius(&name, depth, edge_kinds, DEFAULT_LIMIT)?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "Functions that READ this env var, plus .env.example files that document it. Returns names and paths only — never secret values. For impact of changing the var, use blast_radius."
  )]
  fn env_usage(
    &self,
    Parameters(EnvUsageParams { name }): Parameters<EnvUsageParams>,
  ) -> Result<String, String> {
    self.with_session(|session| {
      let response = session.env_usage(&name, DEFAULT_LIMIT)?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "Outgoing subgraph from an HTTP route or GraphQL operation: HANDLES/RESOLVES → handler fn → CALLS → READS/WRITES. Prefer over neighbors for route → data."
  )]
  fn route_to_data(
    &self,
    Parameters(RouteToDataParams {
      name,
      depth,
      edge_kinds,
    }): Parameters<RouteToDataParams>,
  ) -> Result<String, String> {
    if depth > MAX_NEIGHBORS_DEPTH {
      return Err(format!(
        "depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}"
      ));
    }
    self.with_session(|session| {
      let response = session.route_to_data(&name, depth, edge_kinds, DEFAULT_LIMIT)?;
      Ok(serde_json::to_string(&response)?)
    })
  }

  #[tool(
    description = "Graph size (nodes/edges by kind) plus `indexed_at` (unix seconds, max file_hashes.indexed_at) and `index_age_seconds`. Use to verify index ran and whether the graph is stale — do not guess freshness."
  )]
  fn stats(&self) -> Result<String, String> {
    self.with_session(|session| {
      let response = session.stats()?;
      Ok(serde_json::to_string(&response)?)
    })
  }
}

#[tool_handler(
  name = "ctxspan",
  version = "0.1.0",
  instructions = "Code and system knowledge graph (CALLS, IMPORTS, READS, WRITES, HANDLES). Prefer these tools over grep for call-graph and impact. Workflow: find → callers/callees for a function; env_usage for which code reads an env var (names only, never values); route_to_data for HTTP route → handler → data; blast_radius for what may be affected by a column/collection/env change (advisory, never 'safe'); neighbors for a local subgraph; stats to check index. Does not return source snippets — use editor read after locating symbols. Graph is static until ctxspan index + MCP reload."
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
