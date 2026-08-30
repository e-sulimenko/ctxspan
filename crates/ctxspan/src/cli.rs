use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use ctxspan_config::{default_config_path, Config, CTXSPAN_DIR};
use ctxspan_core::{
  indexer, GoldenGraph, GraphStore, IndexOptions, MultiGraph, DEFAULT_BLAST_RADIUS_DEPTH,
  DEFAULT_LIMIT, DEFAULT_NEIGHBORS_DEPTH, DEFAULT_ROUTE_TO_DATA_DEPTH, MAX_NEIGHBORS_DEPTH,
};
use ctxspan_extract_clickhouse::ClickHouseExtractor;
use ctxspan_extract_env::EnvVarsExtractor;
use ctxspan_extract_express::ExpressRoutesExtractor;
use ctxspan_extract_fastify::FastifyExtractor;
use ctxspan_extract_graphql::GraphqlExtractor;
use ctxspan_extract_kafka::KafkaExtractor;
use ctxspan_extract_mongo::MongoQueriesExtractor;
use ctxspan_extract_nestjs::NestJsRoutesExtractor;
use ctxspan_extract_nextjs::NextJsExtractor;
use ctxspan_extract_prisma::PrismaExtractor;
use ctxspan_extract_rabbitmq::RabbitMqExtractor;
use ctxspan_extract_react::ReactComponentsExtractor;
use ctxspan_extract_rust::{AxumRoutesExtractor, RustExtractor};
use ctxspan_extract_sequelize::SequelizeExtractor;
use ctxspan_extract_sql::{PgQueriesExtractor, SqlMigrationsExtractor};
use ctxspan_extract_ts::{HttpClientExtractor, TypeScriptExtractor};
use ctxspan_extract_typeorm::TypeOrmExtractor;

#[derive(Parser)]
#[command(
  name = "ctxspan",
  version,
  about = "Graph knowledge base for code and systems (MCP)"
)]
pub struct Cli {
  /// Path to config (repeatable; default: .ctxspan/ctxspan.yaml in current repo)
  #[arg(long, global = true, action = clap::ArgAction::Append)]
  pub config: Vec<PathBuf>,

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
  /// Coverage holes: unhandled routes, unread tables, unresolved gql
  Coverage,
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
    /// Edge kind filter (repeatable; default: READS, WRITES, CALLS, HANDLES, RENDERS, USES_HOOK, RESOLVES, PUBLISHES, CONSUMES, BINDS)
    #[arg(long = "edge-kind")]
    edge_kinds: Vec<String>,
  },
  /// Code that READS an env var (names only, never values)
  EnvUsage { name: String },
  /// Outgoing HANDLES → data plus incoming CALLS (UI component/hook/fn → route or gql)
  RouteToData {
    name: String,
    /// Traversal depth in hops (default 3, max 5)
    #[arg(long, default_value_t = DEFAULT_ROUTE_TO_DATA_DEPTH)]
    depth: usize,
    /// Edge kind filter (repeatable; default: HANDLES, RESOLVES, CALLS, READS, WRITES, PUBLISHES, CONSUMES)
    #[arg(long = "edge-kind")]
    edge_kinds: Vec<String>,
  },
  /// Run MCP server (stdio)
  Serve,
  /// Compare graph against a golden JSON file
  Check { file: PathBuf },
}

fn resolve_config_paths(explicit: &[PathBuf], cwd: &Path) -> Vec<PathBuf> {
  if explicit.is_empty() {
    vec![default_config_path(cwd)]
  } else {
    explicit.to_vec()
  }
}

fn require_single_config<'a>(paths: &'a [PathBuf], command: &str) -> Result<&'a PathBuf> {
  if paths.len() > 1 {
    bail!(
      "{command} accepts one --config (one repository); got {} configs",
      paths.len()
    );
  }
  Ok(&paths[0])
}

pub fn run() -> Result<()> {
  let cli = Cli::parse();
  let cwd = std::env::current_dir()?;
  let config_paths = resolve_config_paths(&cli.config, &cwd);

  match &cli.command {
    Command::Init { path, force } => {
      if cli.config.len() > 1 {
        bail!(
          "init accepts one --config (creates a single repo); got {} configs",
          cli.config.len()
        );
      }
      let config_path = Config::init_at(path, *force)?;
      println!("Created {CTXSPAN_DIR}/ (config: {})", config_path.display());
      println!("Next: ctxspan index");
      Ok(())
    }
    Command::Index { path, force } => {
      let config_path = require_single_config(&config_paths, "index")?;
      run_index(config_path, path, *force)
    }
    Command::Check { file } => {
      let config_path = require_single_config(&config_paths, "check")?;
      run_check(config_path, file)
    }
    Command::Find { name } => run_find(&config_paths, name),
    Command::Callers { name } => run_callers(&config_paths, name),
    Command::Callees { name } => run_callees(&config_paths, name),
    Command::References { name } => run_references(&config_paths, name),
    Command::Stats => run_stats(&config_paths),
    Command::Coverage => run_coverage(&config_paths),
    Command::Neighbors {
      name,
      depth,
      edge_kinds,
    } => run_neighbors(&config_paths, name, *depth, edge_kinds),
    Command::BlastRadius {
      name,
      depth,
      edge_kinds,
    } => run_blast_radius(&config_paths, name, *depth, edge_kinds),
    Command::EnvUsage { name } => run_env_usage(&config_paths, name),
    Command::RouteToData {
      name,
      depth,
      edge_kinds,
    } => run_route_to_data(&config_paths, name, *depth, edge_kinds),
    Command::Serve => ctxspan_mcp::serve(&config_paths),
  }
}

fn open_graphs(config_paths: &[PathBuf]) -> Result<MultiGraph> {
  MultiGraph::open(config_paths)
}

fn print_json<T: serde::Serialize>(value: &T) -> Result<()> {
  println!("{}", serde_json::to_string(value)?);
  Ok(())
}

fn run_find(config_paths: &[PathBuf], name: &str) -> Result<()> {
  let mut graphs = open_graphs(config_paths)?;
  print_json(&graphs.find(name, DEFAULT_LIMIT, None)?)
}

fn run_callers(config_paths: &[PathBuf], name: &str) -> Result<()> {
  let mut graphs = open_graphs(config_paths)?;
  print_json(&graphs.callers(name, DEFAULT_LIMIT, None)?)
}

fn run_callees(config_paths: &[PathBuf], name: &str) -> Result<()> {
  let mut graphs = open_graphs(config_paths)?;
  print_json(&graphs.callees(name, DEFAULT_LIMIT, None)?)
}

fn run_references(config_paths: &[PathBuf], name: &str) -> Result<()> {
  let mut graphs = open_graphs(config_paths)?;
  print_json(&graphs.references(name, DEFAULT_LIMIT, None)?)
}

fn run_stats(config_paths: &[PathBuf]) -> Result<()> {
  let mut graphs = open_graphs(config_paths)?;
  print_json(&graphs.stats(None)?)
}

fn run_coverage(config_paths: &[PathBuf]) -> Result<()> {
  let mut graphs = open_graphs(config_paths)?;
  print_json(&graphs.coverage(DEFAULT_LIMIT, None)?)
}

fn run_neighbors(
  config_paths: &[PathBuf],
  name: &str,
  depth: usize,
  edge_kinds: &[String],
) -> Result<()> {
  if depth > MAX_NEIGHBORS_DEPTH {
    bail!("depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}");
  }
  let mut graphs = open_graphs(config_paths)?;
  let kinds = if edge_kinds.is_empty() {
    None
  } else {
    Some(edge_kinds.to_vec())
  };
  print_json(&graphs.neighbors(name, depth, kinds, DEFAULT_LIMIT, None)?)
}

fn run_blast_radius(
  config_paths: &[PathBuf],
  name: &str,
  depth: usize,
  edge_kinds: &[String],
) -> Result<()> {
  if depth > MAX_NEIGHBORS_DEPTH {
    bail!("depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}");
  }
  let mut graphs = open_graphs(config_paths)?;
  let kinds = if edge_kinds.is_empty() {
    None
  } else {
    Some(edge_kinds.to_vec())
  };
  print_json(&graphs.blast_radius(name, depth, kinds, DEFAULT_LIMIT, None)?)
}

fn run_env_usage(config_paths: &[PathBuf], name: &str) -> Result<()> {
  let mut graphs = open_graphs(config_paths)?;
  print_json(&graphs.env_usage(name, DEFAULT_LIMIT, None)?)
}

fn run_route_to_data(
  config_paths: &[PathBuf],
  name: &str,
  depth: usize,
  edge_kinds: &[String],
) -> Result<()> {
  if depth > MAX_NEIGHBORS_DEPTH {
    bail!("depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}");
  }
  let mut graphs = open_graphs(config_paths)?;
  let kinds = if edge_kinds.is_empty() {
    None
  } else {
    Some(edge_kinds.to_vec())
  };
  print_json(&graphs.route_to_data(name, depth, kinds, DEFAULT_LIMIT, None)?)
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
      &SequelizeExtractor,
      &KafkaExtractor,
      &PrismaExtractor,
      &TypeOrmExtractor,
      &NextJsExtractor,
      &RabbitMqExtractor,
      &ClickHouseExtractor,
      &FastifyExtractor,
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
