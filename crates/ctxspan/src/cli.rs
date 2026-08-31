use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use ctxspan_config::{
  find_repo_config_yaml, find_repo_root_with_ctxspan, home_ctxspan_dir, repo_graph_db, Config,
  CTXSPAN_DIR,
};
use ctxspan_core::{
  indexer, GoldenGraph, GraphMeta, GraphStore, IndexOptions, MultiGraph, DEFAULT_BLAST_RADIUS_DEPTH,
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
use ctxspan_extract_redux::ReduxExtractor;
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
  /// Path to config (repeatable; fixtures / tests). Default: walk-up `.ctxspan` + home yaml.
  #[arg(long, global = true, action = clap::ArgAction::Append)]
  pub config: Vec<PathBuf>,

  #[command(subcommand)]
  pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
  /// Create repo `.ctxspan/` (graph.db after index) and `~/.ctxspan/ctxspan.yaml` if missing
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

fn resolve_metas(explicit: &[PathBuf], cwd: &Path) -> Result<Vec<GraphMeta>> {
  if !explicit.is_empty() {
    return explicit.iter().map(GraphMeta::from_config_yaml).collect();
  }
  Ok(vec![discover_meta(cwd)?])
}

fn discover_meta(cwd: &Path) -> Result<GraphMeta> {
  if let Some(yaml) = find_repo_config_yaml(cwd) {
    return GraphMeta::from_config_yaml(&yaml);
  }
  let root = find_repo_root_with_ctxspan(cwd).ok_or_else(|| {
    anyhow::anyhow!(
      "no {CTXSPAN_DIR}/ found (walked from {}); run `ctxspan init` first",
      cwd.display()
    )
  })?;
  let root = fs::canonicalize(&root)
    .with_context(|| format!("resolve repository root {}", root.display()))?;
  let home_dir = home_ctxspan_dir();
  let settings = Config::ensure_home_yaml(&home_dir, false)?;
  let graph_db = repo_graph_db(&root);
  Ok(GraphMeta {
    root,
    config: settings,
    graph_db,
  })
}

fn require_single_meta<'a>(metas: &'a [GraphMeta], command: &str) -> Result<&'a GraphMeta> {
  if metas.len() > 1 {
    bail!(
      "{command} accepts one --config (one repository); got {} configs",
      metas.len()
    );
  }
  Ok(&metas[0])
}

fn load_index_settings(meta: &GraphMeta) -> Result<Config> {
  if meta.config.exists() {
    Config::load(&meta.config)
  } else {
    Ok(Config::template())
  }
}

pub fn run() -> Result<()> {
  let cli = Cli::parse();
  let cwd = std::env::current_dir()?;

  match &cli.command {
    Command::Init { path, force } => {
      if cli.config.len() > 1 {
        bail!(
          "init accepts one --config (creates a single repo); got {} configs",
          cli.config.len()
        );
      }
      let home = Config::init_at(path, *force)?;
      println!(
        "Created {CTXSPAN_DIR}/ (graph.db after index; home config: {})",
        home.display()
      );
      println!("Next: ctxspan index");
      Ok(())
    }
    other => {
      let metas = resolve_metas(&cli.config, &cwd)?;
      match other {
        Command::Init { .. } => unreachable!(),
        Command::Index { path, force } => {
          let meta = require_single_meta(&metas, "index")?;
          run_index(meta, path, *force)
        }
        Command::Check { file } => {
          let meta = require_single_meta(&metas, "check")?;
          run_check(meta, file)
        }
        Command::Find { name } => run_find(&metas, name),
        Command::Callers { name } => run_callers(&metas, name),
        Command::Callees { name } => run_callees(&metas, name),
        Command::References { name } => run_references(&metas, name),
        Command::Stats => run_stats(&metas),
        Command::Coverage => run_coverage(&metas),
        Command::Neighbors {
          name,
          depth,
          edge_kinds,
        } => run_neighbors(&metas, name, *depth, edge_kinds),
        Command::BlastRadius {
          name,
          depth,
          edge_kinds,
        } => run_blast_radius(&metas, name, *depth, edge_kinds),
        Command::EnvUsage { name } => run_env_usage(&metas, name),
        Command::RouteToData {
          name,
          depth,
          edge_kinds,
        } => run_route_to_data(&metas, name, *depth, edge_kinds),
        Command::Serve => ctxspan_mcp::serve_metas(metas),
      }
    }
  }
}

fn open_graphs(metas: &[GraphMeta]) -> Result<MultiGraph> {
  MultiGraph::open_metas(metas.to_vec())
}

fn print_json<T: serde::Serialize>(value: &T) -> Result<()> {
  println!("{}", serde_json::to_string(value)?);
  Ok(())
}

fn run_find(metas: &[GraphMeta], name: &str) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  print_json(&graphs.find(name, DEFAULT_LIMIT, None)?)
}

fn run_callers(metas: &[GraphMeta], name: &str) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  print_json(&graphs.callers(name, DEFAULT_LIMIT, None)?)
}

fn run_callees(metas: &[GraphMeta], name: &str) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  print_json(&graphs.callees(name, DEFAULT_LIMIT, None)?)
}

fn run_references(metas: &[GraphMeta], name: &str) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  print_json(&graphs.references(name, DEFAULT_LIMIT, None)?)
}

fn run_stats(metas: &[GraphMeta]) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  print_json(&graphs.stats(None)?)
}

fn run_coverage(metas: &[GraphMeta]) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  print_json(&graphs.coverage(DEFAULT_LIMIT, None)?)
}

fn run_neighbors(
  metas: &[GraphMeta],
  name: &str,
  depth: usize,
  edge_kinds: &[String],
) -> Result<()> {
  if depth > MAX_NEIGHBORS_DEPTH {
    bail!("depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}");
  }
  let mut graphs = open_graphs(metas)?;
  let kinds = if edge_kinds.is_empty() {
    None
  } else {
    Some(edge_kinds.to_vec())
  };
  print_json(&graphs.neighbors(name, depth, kinds, DEFAULT_LIMIT, None)?)
}

fn run_blast_radius(
  metas: &[GraphMeta],
  name: &str,
  depth: usize,
  edge_kinds: &[String],
) -> Result<()> {
  if depth > MAX_NEIGHBORS_DEPTH {
    bail!("depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}");
  }
  let mut graphs = open_graphs(metas)?;
  let kinds = if edge_kinds.is_empty() {
    None
  } else {
    Some(edge_kinds.to_vec())
  };
  print_json(&graphs.blast_radius(name, depth, kinds, DEFAULT_LIMIT, None)?)
}

fn run_env_usage(metas: &[GraphMeta], name: &str) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  print_json(&graphs.env_usage(name, DEFAULT_LIMIT, None)?)
}

fn run_route_to_data(
  metas: &[GraphMeta],
  name: &str,
  depth: usize,
  edge_kinds: &[String],
) -> Result<()> {
  if depth > MAX_NEIGHBORS_DEPTH {
    bail!("depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}");
  }
  let mut graphs = open_graphs(metas)?;
  let kinds = if edge_kinds.is_empty() {
    None
  } else {
    Some(edge_kinds.to_vec())
  };
  print_json(&graphs.route_to_data(name, depth, kinds, DEFAULT_LIMIT, None)?)
}

fn run_check(meta: &GraphMeta, golden_path: &Path) -> Result<()> {
  if !meta.graph_db.is_file() {
    bail!(
      "graph database not found at {}; run `ctxspan index` first",
      meta.graph_db.display()
    );
  }

  let store = GraphStore::open(&meta.graph_db)
    .with_context(|| format!("open graph database {}", meta.graph_db.display()))?;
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

fn run_index(meta: &GraphMeta, path: &PathBuf, force: bool) -> Result<()> {
  let start = std::time::Instant::now();

  let config = load_index_settings(meta)?;
  let repo_root = if path.as_os_str() == "." {
    meta.root.clone()
  } else {
    fs::canonicalize(path).with_context(|| format!("resolve repository root {}", path.display()))?
  };

  let plan = indexer::plan(&repo_root, &config.ignore)?;
  let graph_path = meta.graph_db.clone();
  if let Some(parent) = graph_path.parent() {
    fs::create_dir_all(parent).ok();
  }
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
      &ReduxExtractor,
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
