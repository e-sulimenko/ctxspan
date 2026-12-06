use std::sync::{Arc, Mutex};

use anyhow::{bail, Result};
use ctxspan_core::{
  extract_anchors, FindMode, ImpactQuery, MultiGraph, SpanResponse, DEFAULT_BLAST_RADIUS_DEPTH,
  DEFAULT_IMPACT_DEPTH, DEFAULT_LIMIT, DEFAULT_NEIGHBORS_DEPTH, DEFAULT_ROUTE_TO_DATA_DEPTH,
  DEFAULT_SPAN_BUDGET, MAX_IMPACT_LIMIT, MAX_NEIGHBORS_DEPTH, MAX_SPAN_ANCHORS, MAX_SPAN_BUDGET,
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
struct BoundaryParams {
  #[schemars(description = "Symbol name or node id")]
  name: String,
  #[serde(default)]
  #[schemars(
    description = "Skip this many entries in imported_by and imports (each page is 50). Use the offset from next_step to continue."
  )]
  offset: Option<usize>,
  #[serde(default)]
  #[schemars(
    description = "Optional repo root filter (substring or exact path). Narrows which graph.db to search when several --config are loaded."
  )]
  root: Option<String>,
}

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
struct FindParams {
  #[schemars(description = "Symbol name or node id")]
  name: String,
  #[serde(default)]
  #[schemars(
    description = "Force case-insensitive substring matching on id and name. Without it, find tries exact matching first and falls back to substring matches only when nothing matches."
  )]
  contains: bool,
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
    description = "Edge kind filter (default: READS, WRITES, CALLS, IMPORTS, EXTENDS, IMPLEMENTS, HANDLES, RENDERS, USES_HOOK, RESOLVES, PUBLISHES, CONSUMES, BINDS)"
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
  #[serde(default)]
  #[schemars(description = "Include holes in test files/specs (default: excluded).")]
  include_tests: bool,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct ExplainParams {
  #[schemars(
    description = "Symbol name or node id (fn, route, gql, column, table, collection, env, topic, …)"
  )]
  name: String,
  #[serde(default)]
  #[schemars(
    description = "Optional repo root filter (substring or exact path). Narrows which graph.db to search when several --config are loaded."
  )]
  root: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct ImpactParams {
  #[schemars(
    description = "Changed paths, repo-relative (`./…` and absolute paths are also accepted). Pass the output of `git diff --name-only`, one path per item. This tool never runs git."
  )]
  paths: Vec<String>,
  #[serde(default = "default_impact_depth")]
  #[schemars(description = "Traversal depth in hops (default 3, max 5)")]
  depth: usize,
  #[serde(default = "default_impact_limit")]
  #[schemars(description = "Maximum affected nodes in the returned page (default 50, max 500)")]
  limit: usize,
  #[serde(default)]
  #[schemars(
    description = "Include test files and test targets (*.spec.*, *.test.*, tests/, __tests__/, __mocks__/). Default false."
  )]
  include_tests: bool,
  #[serde(default)]
  #[schemars(
    description = "Optional repo root filter (substring or exact path). Narrows which graph.db to search when several --config are loaded. Must match a loaded graph."
  )]
  root: Option<String>,
  #[serde(default)]
  #[schemars(
    description = "Optional workspace yaml path. Must be loaded with `serve --workspace`; an unloaded workspace is an error, not a silent single-graph fallback."
  )]
  workspace: Option<String>,
  #[serde(default)]
  #[schemars(
    description = "Workspace repo name for the changed paths (used to resolve relative paths and to disambiguate a path present in several repos). Requires a loaded workspace."
  )]
  repo: Option<String>,
  #[serde(default)]
  #[schemars(
    description = "Traverse workspace links (default true when a workspace is loaded). Set false for local impact only; `workspace` info then reports `cross_repo_targets: 0`."
  )]
  cross_repo: Option<bool>,
}

fn default_impact_depth() -> usize {
  DEFAULT_IMPACT_DEPTH
}

fn default_impact_limit() -> usize {
  DEFAULT_LIMIT
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct ContextParams {
  #[schemars(
    description = "Free text to package: a user message, an HTTP route, a node id, a file path, or an env name. Up to 8 anchors are extracted."
  )]
  text: String,
  #[serde(default = "default_span_budget")]
  #[schemars(description = "Maximum nodes in the package (default 40, max 200)")]
  budget: usize,
  #[serde(default)]
  #[schemars(
    description = "Optional repo root filter (substring or exact path). Narrows which graph.db to search when several --config are loaded. Must match a loaded graph."
  )]
  root: Option<String>,
}

fn default_span_budget() -> usize {
  DEFAULT_SPAN_BUDGET
}

#[derive(serde::Serialize)]
struct ContextAnswer<'a> {
  /// `ok` | `partial`
  status: &'static str,
  budget: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  root: Option<&'a str>,
  #[serde(flatten)]
  package: SpanResponse,
}

#[derive(serde::Serialize)]
struct ContextNotFound<'a> {
  status: &'static str, // always "not_found"
  anchors: Vec<String>,
  budget: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  root: Option<&'a str>,
  next_step: String,
}

/// Reject a root filter that matches no graph. Returns the single selected repo root
/// (for `ImpactQuery.base_dir`), or `None` when several graphs are in play.
fn selected_root(graphs: &MultiGraph, root: Option<&str>) -> Result<Option<String>> {
  let roots = graphs.selected_roots(root);
  if let Some(filter) = root {
    if roots.is_empty() {
      bail!("root `{filter}` matches no loaded graph");
    }
  }
  Ok(if roots.len() == 1 {
    Some(roots[0].clone())
  } else {
    None
  })
}

#[tool_router]
impl CtxspanServer {
  #[tool(
    description = "Find symbols by short name, partial name, or node id (`fn:crate::foo`, `fn:file#Name`, `component:…#Name`). Matching is exact first and falls back to case-insensitive substring matching when nothing matches; `matched_by` says `exact` or `contains`. Set `contains=true` to force substring matching for discovery. Returns `status` (`ok`, `not_found`, or `partial`) and `next_step` when another query is needed; do not interpret an empty `matches` array alone. Matches include `path` and `line` (1-based) when the extractor recorded them. Short name can match both a Type.method and a free fn; use `fn_role` (`method` | `free`) to tell them apart. With several --config, matches include `root`; optional `root` param filters graphs. Use before callers/callees when the exact id is unknown."
  )]
  fn find(
    &self,
    Parameters(FindParams {
      name,
      contains,
      root,
    }): Parameters<FindParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      let mode = if contains {
        FindMode::Contains
      } else {
        FindMode::Auto
      };
      let response = graphs.find_with_mode(&name, DEFAULT_LIMIT, root.as_deref(), mode)?;
      Ok(graphs.answer_json(root.as_deref(), &response)?)
    })
  }

  #[tool(
    description = "Compare one topic, route, or env id across loaded graphs. `matched` is true when more than one graph has that exact id. Sites list each repo (`root`, `path`, `line`). Does not merge databases and does not create edges between them. Other kinds are omitted. Optional `root` filters which graphs to compare."
  )]
  fn shared(
    &self,
    Parameters(NameParams { name, root }): Parameters<NameParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      let response = graphs.shared(&name, DEFAULT_LIMIT, root.as_deref())?;
      Ok(graphs.answer_json(root.as_deref(), &response)?)
    })
  }

  #[tool(
    description = "IMPORTS that cross a pkg, crate, or mod boundary. `imported_by` are modules outside that import it. `imports` are packages and modules it imports that sit outside it. Internal imports are omitted. Each list is one page of 50: `imported_by_total`/`imports_total` say how many there are, `offset` says which page this is, and `partial: true` plus the `next_step` offset means more pages remain. Does not merge graphs. Optional `root` picks one graph when the name exists in several."
  )]
  fn boundaries(
    &self,
    Parameters(BoundaryParams { name, offset, root }): Parameters<BoundaryParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      let response =
        graphs.boundaries(&name, DEFAULT_LIMIT, offset.unwrap_or(0), root.as_deref())?;
      Ok(graphs.answer_json(root.as_deref(), &response)?)
    })
  }

  #[tool(
    description = "List functions that CALL this symbol. Check `status`: `not_found` and `ambiguous` describe resolution failures; `no_edges` means the symbol exists but no incoming CALLS were extracted and is not proof that source-level calls do not exist. `next_step` gives the safe follow-up. Each caller includes `line` (where that function is defined), `call_line` (the call site), and `confidence` from the CALLS edge. Optional `root` filters which graph when several --config are loaded."
  )]
  fn callers(
    &self,
    Parameters(NameParams { name, root }): Parameters<NameParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      let response = graphs.callers(&name, DEFAULT_LIMIT, root.as_deref())?;
      Ok(graphs.answer_json(root.as_deref(), &response)?)
    })
  }

  #[tool(
    description = "List functions this symbol CALLS. Check `status`: `not_found` and `ambiguous` describe resolution failures; `no_edges` means the symbol exists but no outgoing CALLS were extracted and is not proof that the source body is a leaf. `next_step` gives the safe follow-up. Each callee includes `confidence` from the CALLS edge. Optional `root` filters which graph when several --config are loaded."
  )]
  fn callees(
    &self,
    Parameters(NameParams { name, root }): Parameters<NameParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      let response = graphs.callees(&name, DEFAULT_LIMIT, root.as_deref())?;
      Ok(graphs.answer_json(root.as_deref(), &response)?)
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
      Ok(graphs.answer_json(root.as_deref(), &response)?)
    })
  }

  #[tool(
    description = "Explain one node: its incoming and outgoing static edges with `edge_kind`, `confidence`, and `provenance` (extractor, file, line), a fixed `why` phrase per edge kind, and — per `extractors` — the documented blind spots of the extractor that produced those edges (verbatim from docs/EXTRACTORS.md; `doc: null` means none are documented). One hop only: use route_to_data for handler → data paths and blast_radius for impact. `status` is `ok`, `not_found`, `ambiguous`, `no_edges`, or `unlinked`; check `status` and `next_step` before reading empty arrays — an empty list is not proof that no runtime relation exists. `defined_by` is the DEFINES edge and is not repeated in `incoming`. `omitted_by_limit` means edges were cut by the cap; then `partial` is true. No code snippets. Optional `root` picks one graph when several --config are loaded."
  )]
  fn explain(
    &self,
    Parameters(ExplainParams { name, root }): Parameters<ExplainParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      // Validate the filter so a bad root is a tool error, not `not_found`
      // with a misleading "no graph is loaded" stale stamp.
      let _ = selected_root(graphs, root.as_deref())?;
      let response = graphs.explain(&name, DEFAULT_LIMIT, root.as_deref())?;
      Ok(graphs.answer_json(root.as_deref(), &response)?)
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
      Ok(graphs.answer_json(root.as_deref(), &response)?)
    })
  }

  #[tool(
    description = "Incoming impact subgraph: what may be affected if this node changes (column, collection, env, component, topic, queue). Follows incoming HANDLES/RESOLVES/RENDERS/USES_HOOK/PUBLISHES/CONSUMES/BINDS/IMPORTS/EXTENDS/IMPLEMENTS as well as READS/WRITES/CALLS. Outgoing edges are not the impact. Advisory only — never reports safe. `omitted_by_limit` counts neighbors dropped by the cap; `unlinked` is set when the origin has no static READS/WRITES (or PUBLISHES/CONSUMES). Then `partial` is true and `summary` repeats the reason. An empty walk without that note is still not proof nothing is affected. Optional `root` filters which graph when several --config are loaded."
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
      Ok(graphs.answer_json(root.as_deref(), &response)?)
    })
  }

  #[tool(
    description = "Change set → possibly affected nodes. Pass the paths from `git diff --name-only` (repo-relative; `./…` and absolute paths also work) — this tool never runs git. Two passes start from the nodes of those files: incoming dependents (routes, components, callers) and outgoing effects (HANDLES/RESOLVES/READS/WRITES/PUBLISHES/CONSUMES). Data, env and topic nodes are reported but never expanded. Returns `changed` (seeds), `affected` (one ranked page, severity-first: `distance`, `via`, `relation`, `confidence`, `severity` (`low|medium|high|critical`), `direction`, `path`, `line`), `checklist` (self-contained top-10 with `rank`, `severity`, `why`, `via`; `affected` is not truncated), `files` + `unmatched_files` (paths with no nodes, never silently dropped), `unlinked` (seeds without usable static edges), `summary` (`partial`, `omitted_by_limit`, `worst_severity`, `severity_counts`, `min_confidence`/`median_confidence`/`low_confidence_edges`/`confidence_samples`, `test_targets_excluded`), and `advisory`. Defaults: depth 3 (max 5), limit 50 (max 500), test files excluded — set `include_tests=true` to keep them. An empty `affected` list is not proof that nothing is affected. CI gating (`--fail-on`, exit 3) lives in the CLI only. Optional `root` filters which graph when several --config are loaded. When `serve --workspace` is active, cross-repo links are followed by default; pass `workspace`, `repo` and/or `cross_repo=false`. Cross-repo targets are advisory static links, not runtime traffic; a missing link is not proof that nothing else is affected."
  )]
  fn impact(
    &self,
    Parameters(ImpactParams {
      paths,
      depth,
      limit,
      include_tests,
      root,
      workspace,
      repo,
      cross_repo,
    }): Parameters<ImpactParams>,
  ) -> Result<String, String> {
    if paths.is_empty() {
      return Err(
        "paths is empty; pass the changed files, e.g. the output of `git diff --name-only`"
          .to_owned(),
      );
    }
    if depth > MAX_NEIGHBORS_DEPTH {
      return Err(format!(
        "depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}"
      ));
    }
    if limit == 0 || limit > MAX_IMPACT_LIMIT {
      return Err(format!("limit {limit} is outside 1..={MAX_IMPACT_LIMIT}"));
    }
    self.with_graphs(|graphs| {
      let workspace_active = graphs.workspace().is_some();
      if let Some(path) = &workspace {
        if !workspace_active {
          return Err(anyhow::anyhow!(
            "workspace `{path}` is not loaded; restart serve with --workspace {path}"
          ));
        }
        if let Some(runtime) = graphs.workspace() {
          let loaded = runtime.config_path.display().to_string();
          if !loaded.ends_with(path.as_str()) && !path.ends_with(&loaded) {
            return Err(anyhow::anyhow!(
              "workspace `{path}` is not loaded (serve loaded `{loaded}`); restart serve with --workspace {path}"
            ));
          }
        }
      }
      if repo.is_some() && !workspace_active {
        return Err(anyhow::anyhow!(
          "repo requires a workspace; restart serve with --workspace <path>"
        ));
      }

      let base_dir = if let Some(repo_name) = &repo {
        let runtime = graphs
          .workspace()
          .ok_or_else(|| anyhow::anyhow!("workspace is not loaded"))?;
        let wanted = runtime
          .config
          .repo(repo_name)
          .ok_or_else(|| anyhow::anyhow!("workspace repo `{repo_name}` not found"))?;
        Some(wanted.root.display().to_string())
      } else {
        selected_root(graphs, root.as_deref())?
      };

      let query = ImpactQuery {
        files: paths,
        depth,
        limit,
        include_tests,
        base_dir,
        sources: vec!["files".to_owned()],
      };

      if workspace_active {
        let options = ctxspan_core::WorkspaceQuery {
          repo,
          cross_repo: cross_repo.unwrap_or(true),
          refresh: true,
        };
        let response = graphs.impact_workspace(&query, root.as_deref(), &options)?;
        Ok(graphs.answer_json(root.as_deref(), &response)?)
      } else {
        let response = graphs.impact(&query, root.as_deref())?;
        Ok(graphs.answer_json(root.as_deref(), &response)?)
      }
    })
  }

  #[tool(
    description = "Context package for free text (a user message, route, node id, file path, env name). Extracts up to 8 anchors, resolves them, and returns one bounded subgraph of nodes and edges — the same package as `ctxspan span`. `budget` caps nodes (default 40, max 200); when the budget or an ambiguous anchor truncates the package, `partial` is true and `limits` says why. Always returns `status` (`ok`, `partial`, or `not_found`); `not_found` includes the attempted `anchors` and a `next_step` instead of an empty string. Never returns source snippets. Optional `root` filters which graph when several --config are loaded."
  )]
  fn context(
    &self,
    Parameters(ContextParams { text, budget, root }): Parameters<ContextParams>,
  ) -> Result<String, String> {
    if budget == 0 || budget > MAX_SPAN_BUDGET {
      return Err(format!("budget {budget} is outside 1..={MAX_SPAN_BUDGET}"));
    }
    self.with_graphs(|graphs| {
      // Validate the filter even when span would return None, so a bad root is not
      // reported as "not_found" (or as "no graph is loaded" via the stale stamp).
      let _ = selected_root(graphs, root.as_deref())?;

      match graphs.span(&text, budget, root.as_deref())? {
        Some(package) => {
          let status = if package.partial { "partial" } else { "ok" };
          let answer = ContextAnswer {
            status,
            budget,
            root: root.as_deref(),
            package,
          };
          Ok(graphs.answer_json(root.as_deref(), &answer)?)
        }
        None => {
          let anchors: Vec<String> = extract_anchors(&text)
            .into_iter()
            .take(MAX_SPAN_ANCHORS)
            .collect();
          let next_step = if anchors.is_empty() {
            "No anchors found. Include an HTTP route (`POST /api/users`), a node id \
              (`column:public.users.email`), a file path (`src/users.ts`), an env name \
              (`DATABASE_URL`), or a backticked symbol."
              .to_owned()
          } else {
            "Anchors were extracted but none resolve in the graph. Run `ctxspan index`, pass `root` \
              when several repositories are loaded, or call find with a partial name."
              .to_owned()
          };
          let answer = ContextNotFound {
            status: "not_found",
            anchors,
            budget,
            root: root.as_deref(),
            next_step,
          };
          Ok(graphs.answer_json(root.as_deref(), &answer)?)
        }
      }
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
      Ok(graphs.answer_json(root.as_deref(), &response)?)
    })
  }

  #[tool(
    description = "Subgraph from an HTTP route or GraphQL operation: outgoing HANDLES/RESOLVES → handler → CALLS/READS/WRITES/PUBLISHES/CONSUMES, plus incoming CALLS (UI component/hook/fn → route or gql). Check `status` before reading empty arrays: `not_found`, `ambiguous`, and `unlinked` include `next_step`. `unlinked` is set when the route has no HANDLES, the *root* operation has no RESOLVES (a nested field such as `Query.job.list` may reach data directly through READS/WRITES, ADR-035 — only `gql:Type.root` needs RESOLVES), or the path has no static data edge; `unlinked_kind` says which (`no_handler`, `no_resolver`, `no_data`, `external` when the chain ends at another service/ClickHouse/blockchain/outbox, or `test_fixture` when the node is defined in a test file), and `partial` is then true. A `gql_op:<OperationName>` start follows ALIASES to the shared `gql:` contract node. `omitted_by_limit` counts neighbors dropped by the cap. Optional `root` filters which graph when several --config are loaded."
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
      Ok(graphs.answer_json(root.as_deref(), &response)?)
    })
  }

  #[tool(
    description = "Graph size (nodes/edges by kind) plus `indexed_at` (unix seconds, max file_hashes.indexed_at), `index_age_seconds`, `serve_started_at` (unix seconds, first open of this process), and `memory_loaded_at` (unix seconds, last petgraph rebuild). Traversal reloads petgraph after `ctxspan index` without restarting serve; a new ctxspan binary still needs a process restart. With several --config, top-level totals are sums and `graphs` lists each repo (root, config, same stats fields); `indexed_at` is the oldest. Every tool response sets `stale: true` and `stale_reason` when this age is over one hour or the index has no timestamp. Optional `root` filters which graph to report."
  )]
  fn stats(
    &self,
    Parameters(StatsParams { root }): Parameters<StatsParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      let response = graphs.stats(root.as_deref())?;
      Ok(graphs.answer_json(root.as_deref(), &response)?)
    })
  }

  #[tool(
    description = "Holes in the graph: route without HANDLES, table/ch_table/collection without incoming READS|WRITES, **root** gql operation without RESOLVES (nested fields are not operations, ADR-035). Prefer this over guessing from empty blast_radius/neighbors — empty impact is not the same as a failed tool. Optional `root` filters which graph when several --config are loaded."
  )]
  fn coverage(
    &self,
    Parameters(CoverageParams {
      root,
      include_tests,
    }): Parameters<CoverageParams>,
  ) -> Result<String, String> {
    self.with_graphs(|graphs| {
      let response =
        graphs.coverage_with_test_policy(DEFAULT_LIMIT, root.as_deref(), include_tests)?;
      Ok(graphs.answer_json(root.as_deref(), &response)?)
    })
  }
}

#[tool_handler(
  name = "ctxspan",
  version = "0.1.0",
  instructions = "Code and system knowledge graph (CALLS, IMPORTS, READS, WRITES, HANDLES). Prefer these tools over grep for call-graph and impact. Workflow: find → check status → callers/callees for a resolved function. When the input is a change set (PR, diff, migration), start with impact instead of chaining find → callers → blast_radius. Never infer 'absent' from an empty array alone: follow `status` and `next_step`; `no_edges` and `unlinked` explicitly mean the graph may be incomplete. Use env_usage for which code reads an env var (names only, never values); route_to_data for HTTP route → handler → data; impact for a change set — run `git diff --name-only` in the shell first and pass those paths (repo-relative) to impact, which never runs git itself; context to package free text (a route, node id, path, env name) into one bounded subgraph, returning `status: not_found` plus `anchors` and `next_step` when nothing resolves; blast_radius for what may be affected by a column/collection/env change (advisory, never 'safe'); neighbors for a local subgraph; coverage for holes (unhandled routes, unread tables, unresolved gql — prefer over guessing from empty blast_radius); stats to check index. `shared` compares a topic, route, or env id across --config graphs (`matched` when more than one graph has it) and does not merge them. `boundaries` lists IMPORTS that cross a pkg, crate, or mod; internal imports are omitted. `explain` gives one node's static edges with provenance and the documented blind spots of those extractors — use it before trusting an empty `callers`/`blast_radius` answer. One serve can attach several --config (separate graph.db per repo; node ids are not prefixed). Optional `root` filters by repo path when a name exists in more than one graph. Does not return source snippets — use editor read after locating symbols. Graph is static until ctxspan index; petgraph reload after index is automatic. A response with `stale: true` is older than one hour or has no index timestamp — run ctxspan index before trusting it. Restart the MCP process (or Cursor Cmd+Q) after rebuilding the ctxspan binary — Reload in Settings often does not pick up a new binary."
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
