use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use ctxspan_config::{default_config_path, Config, CTXSPAN_DIR};
use ctxspan_core::{
  indexer, GoldenGraph, GraphQuery, GraphStore, IndexOptions, DEFAULT_BLAST_RADIUS_DEPTH,
  DEFAULT_LIMIT, DEFAULT_NEIGHBORS_DEPTH, DEFAULT_ROUTE_TO_DATA_DEPTH, MAX_NEIGHBORS_DEPTH,
};
use ctxspan_extract_env::EnvVarsExtractor;
use ctxspan_extract_express::ExpressRoutesExtractor;
use ctxspan_extract_graphql::GraphqlExtractor;
use ctxspan_extract_mongo::MongoQueriesExtractor;
use ctxspan_extract_nestjs::NestJsRoutesExtractor;
use ctxspan_extract_react::ReactComponentsExtractor;
use ctxspan_extract_rust::{AxumRoutesExtractor, RustExtractor};
use ctxspan_extract_sql::{PgQueriesExtractor, SqlMigrationsExtractor};
use ctxspan_extract_ts::{HttpClientExtractor, TypeScriptExtractor};

#[derive(Parser)]
#[command(
  name = "ctxspan",
  version,
  about = "Graph knowledge base for code and systems (MCP)"
)]
pub struct Cli {
  /// Path to config (default: .ctxspan/ctxspan.yaml in current repo)
  #[arg(long, global = true)]
  pub config: Option<PathBuf>,

  #[command(subcommand)]
  pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
  /// Create .ctxspan/ directory and ctxspan.yaml
  Init {
    /// Repository root (where .ctxspan/ will be created)
    #[arg(default_value = ".")]
    path: PathBuf,
    /// Overwrite existing config
    #[arg(long, short)]
    force: bool,
  },
  /// Scan a repository and build the graph
  Index {
    /// Repository root (optional; config root is used when omitted)
    #[arg(default_value = ".")]
    path: PathBuf,
    /// Full rebuild; ignore incremental file hash cache
    #[arg(long, short)]
    force: bool,
  },
  /// Find a symbol by name
  Find { name: String },
  /// List callers of a function
  Callers { name: String },
  /// List callees of a function
  Callees { name: String },
  /// List all references to a symbol
  References { name: String },
  /// Show graph statistics
  Stats,
  /// Explore neighbors around a symbol
  Neighbors {
    name: String,
    /// Traversal depth in hops (default 2, max 5)
    #[arg(long, default_value_t = DEFAULT_NEIGHBORS_DEPTH)]
    depth: usize,
    /// Edge kind filter (repeatable; default: all except DEFINES)
    #[arg(long = "edge-kind")]
    edge_kinds: Vec<String>,
  },
  /// Incoming impact subgraph (what may be affected)
  BlastRadius {
    name: String,
    /// Traversal depth in hops (default 3, max 5)
    #[arg(long, default_value_t = DEFAULT_BLAST_RADIUS_DEPTH)]
    depth: usize,
    /// Edge kind filter (repeatable; default: READS, WRITES, CALLS, HANDLES, RENDERS, USES_HOOK, RESOLVES)
    #[arg(long = "edge-kind")]
    edge_kinds: Vec<String>,
  },
  /// Code that READS an env var (names only, never values)
  EnvUsage { name: String },
  /// Outgoing subgraph from an HTTP route or GraphQL operation to handlers and data
  RouteToData {
    name: String,
    /// Traversal depth in hops (default 3, max 5)
    #[arg(long, default_value_t = DEFAULT_ROUTE_TO_DATA_DEPTH)]
    depth: usize,
    /// Edge kind filter (repeatable; default: HANDLES, RESOLVES, CALLS, READS, WRITES)
    #[arg(long = "edge-kind")]
    edge_kinds: Vec<String>,
  },
  /// Run MCP server (stdio)
  Serve,
  /// Compare graph against a golden JSON file
  Check { file: PathBuf },
}

fn resolve_config_path(explicit: Option<PathBuf>, cwd: &PathBuf) -> PathBuf {
  explicit.unwrap_or_else(|| default_config_path(cwd))
}

pub fn run() -> Result<()> {
  let cli = Cli::parse();
  let cwd = std::env::current_dir()?;

  match &cli.command {
    Command::Init { path, force } => {
      let config_path = Config::init_at(path, *force)?;
      println!("Created {CTXSPAN_DIR}/ (config: {})", config_path.display());
      println!("Next: ctxspan index");
      Ok(())
    }
    other => {
      let config_path = resolve_config_path(cli.config.clone(), &cwd);

      match other {
        Command::Index { path, force } => run_index(&config_path, path, *force),
        Command::Find { name } => run_find(&config_path, name),
        Command::Callers { name } => run_callers(&config_path, name),
        Command::Callees { name } => run_callees(&config_path, name),
        Command::References { name } => run_references(&config_path, name),
        Command::Stats => run_stats(&config_path),
        Command::Neighbors {
          name,
          depth,
          edge_kinds,
        } => run_neighbors(&config_path, name, *depth, edge_kinds),
        Command::BlastRadius {
          name,
          depth,
          edge_kinds,
        } => run_blast_radius(&config_path, name, *depth, edge_kinds),
        Command::EnvUsage { name } => run_env_usage(&config_path, name),
        Command::RouteToData {
          name,
          depth,
          edge_kinds,
        } => run_route_to_data(&config_path, name, *depth, edge_kinds),
        Command::Serve => ctxspan_mcp::serve(&config_path),
        Command::Check { file } => run_check(&config_path, file),
        Command::Init { .. } => unreachable!(),
      }
    }
  }
}

fn open_graph(config_path: &Path) -> Result<GraphQuery> {
  if !config_path.exists() {
    bail!(
      "config not found at {}; run `ctxspan init` first",
      config_path.display()
    );
  }
  let config = Config::load(config_path)?;
  let graph_path = config.graph_db_path(config_path);
  GraphQuery::open(&graph_path)
}

fn print_json<T: serde::Serialize>(value: &T) -> Result<()> {
  println!("{}", serde_json::to_string(value)?);
  Ok(())
}

fn run_find(config_path: &Path, name: &str) -> Result<()> {
  let query = open_graph(config_path)?;
  print_json(&query.find(name, DEFAULT_LIMIT)?)
}

fn run_callers(config_path: &Path, name: &str) -> Result<()> {
  let query = open_graph(config_path)?;
  print_json(&query.callers(name, DEFAULT_LIMIT)?)
}

fn run_callees(config_path: &Path, name: &str) -> Result<()> {
  let query = open_graph(config_path)?;
  print_json(&query.callees(name, DEFAULT_LIMIT)?)
}

fn run_references(config_path: &Path, name: &str) -> Result<()> {
  let query = open_graph(config_path)?;
  print_json(&query.references(name, DEFAULT_LIMIT)?)
}

fn run_stats(config_path: &Path) -> Result<()> {
  let query = open_graph(config_path)?;
  print_json(&query.stats()?)
}

fn run_neighbors(
  config_path: &Path,
  name: &str,
  depth: usize,
  edge_kinds: &[String],
) -> Result<()> {
  if depth > MAX_NEIGHBORS_DEPTH {
    bail!("depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}");
  }
  let query = open_graph(config_path)?;
  let kinds = if edge_kinds.is_empty() {
    None
  } else {
    Some(edge_kinds.to_vec())
  };
  print_json(&query.neighbors(name, depth, kinds, DEFAULT_LIMIT)?)
}

fn run_blast_radius(
  config_path: &Path,
  name: &str,
  depth: usize,
  edge_kinds: &[String],
) -> Result<()> {
  if depth > MAX_NEIGHBORS_DEPTH {
    bail!("depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}");
  }
  let query = open_graph(config_path)?;
  let kinds = if edge_kinds.is_empty() {
    None
  } else {
    Some(edge_kinds.to_vec())
  };
  print_json(&query.blast_radius(name, depth, kinds, DEFAULT_LIMIT)?)
}

fn run_env_usage(config_path: &Path, name: &str) -> Result<()> {
  let query = open_graph(config_path)?;
  print_json(&query.env_usage(name, DEFAULT_LIMIT)?)
}

fn run_route_to_data(
  config_path: &Path,
  name: &str,
  depth: usize,
  edge_kinds: &[String],
) -> Result<()> {
  if depth > MAX_NEIGHBORS_DEPTH {
    bail!("depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}");
  }
  let query = open_graph(config_path)?;
  let kinds = if edge_kinds.is_empty() {
    None
  } else {
    Some(edge_kinds.to_vec())
  };
  print_json(&query.route_to_data(name, depth, kinds, DEFAULT_LIMIT)?)
}

fn run_check(config_path: &Path, golden_path: &Path) -> Result<()> {
  if !config_path.exists() {
    bail!(
      "config not found at {}; run `ctxspan init` first",
      config_path.display()
    );
  }
  let config = Config::load(config_path)?;
  let graph_path = config.graph_db_path(config_path);
  if !graph_path.is_file() {
    bail!(
      "graph database not found at {}; run `ctxspan index` first",
      graph_path.display()
    );
  }

  let store = GraphStore::open(&graph_path)
    .with_context(|| format!("open graph database {}", graph_path.display()))?;
  let golden = GoldenGraph::load(golden_path)?;
  let report = golden.check(&store)?;
  if report.passed {
    println!("OK {}", golden_path.display());
    Ok(())
  } else {
    eprintln!("FAIL {}", golden_path.display());
    for err in &report.errors {
      eprintln!("  {err}");
    }
    bail!("golden check failed with {} error(s)", report.errors.len());
  }
}

fn run_index(config_path: &PathBuf, path: &PathBuf, force: bool) -> Result<()> {
  if !config_path.exists() {
    bail!(
      "config not found at {}; run `ctxspan init` first",
      config_path.display()
    );
  }

  let start = std::time::Instant::now();

  let config = Config::load(config_path)?;
  let repo_root = if path.as_os_str() == "." {
    config.repo_root(config_path)?
  } else {
    fs::canonicalize(path).with_context(|| format!("resolve repository root {}", path.display()))?
  };

  let plan = indexer::plan(&repo_root, &config.ignore)?;
  let graph_path = config.graph_db_path(config_path);
  let options = IndexOptions {
    force,
    incremental: config.index.incremental,
  };
  let report = indexer::run(
    &plan,
    &[
      &RustExtractor,
      &AxumRoutesExtractor,
      &SqlMigrationsExtractor,
      &TypeScriptExtractor,
      &PgQueriesExtractor,
      &MongoQueriesExtractor,
      &EnvVarsExtractor,
      &ExpressRoutesExtractor,
      &NestJsRoutesExtractor,
      &GraphqlExtractor,
      &ReactComponentsExtractor,
      &HttpClientExtractor,
    ],
    &graph_path,
    options,
  )?;
  let elapsed_ms = start.elapsed().as_millis();

  println!(
    "Indexed {} files (skipped {}), {} nodes, {} edges in {} ms → {}",
    report.files_indexed,
    report.files_skipped,
    report.nodes,
    report.edges,
    elapsed_ms,
    graph_path.display()
  );
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use clap::CommandFactory;

  #[test]
  fn cli_debug_assert() {
    Cli::command().debug_assert();
  }
}
