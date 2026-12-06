use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use ctxspan_config::{
  find_repo_config_yaml, find_repo_root_with_ctxspan, home_config_path, home_ctxspan_dir,
  repo_graph_db, same_path, Config, ExtractorsConfig, CTXSPAN_DIR,
};
use ctxspan_core::{
  extract_anchors, indexer, FindMode, GoldenGraph, GraphMeta, GraphStore, IndexOptions, MultiGraph,
  ProgressState, WorkspaceQuery, DEFAULT_BLAST_RADIUS_DEPTH, DEFAULT_IMPACT_DEPTH, DEFAULT_LIMIT,
  DEFAULT_NEIGHBORS_DEPTH, DEFAULT_PATH_HOPS, DEFAULT_ROUTE_TO_DATA_DEPTH, DEFAULT_SPAN_BUDGET,
  MAX_IMPACT_LIMIT, MAX_NEIGHBORS_DEPTH, MAX_PATH_HOPS, MAX_SPAN_BUDGET,
};

use crate::impact::{ChangeArgs, FailOnGate, ImpactFormat};
use crate::index_progress::{self, ProgressMode};
use crate::registry;
use crate::visualize::PathDirectionArg;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ProgressArg {
  Auto,
  Always,
  Never,
}

impl From<ProgressArg> for ProgressMode {
  fn from(value: ProgressArg) -> Self {
    match value {
      ProgressArg::Auto => ProgressMode::Auto,
      ProgressArg::Always => ProgressMode::Always,
      ProgressArg::Never => ProgressMode::Never,
    }
  }
}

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
  /// Put this binary on PATH and wire MCP into IDEs (`--host all` for every host)
  Setup {
    /// Hosts to configure (repeatable): opencode, cursor, claude, vscode, copilot, windsurf, devin, or all
    #[arg(long = "host", value_name = "HOST", action = clap::ArgAction::Append)]
    host: Vec<String>,
    /// Write the project-scope file (each repo) instead of the global one
    #[arg(long)]
    project: bool,
    /// Print what would change without writing anything
    #[arg(long)]
    dry_run: bool,
    /// Replace an entry that points at a different binary, or write a host that is not detected
    #[arg(long, short)]
    force: bool,
    /// Print the config snippet for each host and exit
    #[arg(long)]
    print: bool,
  },
  /// Diagnose install, repo graph and IDE MCP configs (read-only)
  Doctor {
    /// Machine-readable JSON on stdout
    #[arg(long)]
    json: bool,
  },
  /// List built-in extractors and whether this repo runs them
  Extractors {
    #[command(subcommand)]
    command: ExtractorsCommand,
  },
  /// Download the latest GitHub release for this OS and replace this binary
  Upgrade {
    /// Compare versions only; download nothing
    #[arg(long)]
    check: bool,
    /// Replace a Homebrew/Scoop/Nix managed binary or a development build
    #[arg(long)]
    force: bool,
  },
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
    /// Run only these extractors (comma-separated, repeatable). Wins over config `disable`.
    #[arg(long = "extractors", value_name = "LIST", value_delimiter = ',', action = clap::ArgAction::Append, conflicts_with = "no_extractor")]
    extractors: Vec<String>,
    /// Skip an extractor by name (repeatable)
    #[arg(long = "no-extractor", value_name = "NAME", action = clap::ArgAction::Append)]
    no_extractor: Vec<String>,
    /// Parallel workers (0 = auto: min(cores, 8)); CLI > CTXSPAN_JOBS > index.jobs
    #[arg(long, value_name = "N")]
    jobs: Option<usize>,
    /// Print phase and per-extractor timings to stderr
    #[arg(long)]
    timings: bool,
    /// One JSON object on stdout (`ctxspan.index.v1`); no summary text
    #[arg(long)]
    json: bool,
    /// Suppress progress and the summary line (errors still go to stderr)
    #[arg(long, short)]
    quiet: bool,
    /// Progress rendering: auto (TTY only), always, never
    #[arg(long, value_enum, value_name = "WHEN")]
    progress: Option<ProgressArg>,
    /// Alias for --progress never
    #[arg(long = "no-progress")]
    no_progress: bool,
  },
  /// Incremental index when files change. Ctrl-C stops. Does not index `.ctxspan/`, `.git`, `target`, or `node_modules`.
  Watch {
    /// Repository root
    #[arg(default_value = ".")]
    path: PathBuf,
    /// Run only these extractors (comma-separated, repeatable)
    #[arg(long = "extractors", value_name = "LIST", value_delimiter = ',', action = clap::ArgAction::Append, conflicts_with = "no_extractor")]
    extractors: Vec<String>,
    /// Skip an extractor by name (repeatable)
    #[arg(long = "no-extractor", value_name = "NAME", action = clap::ArgAction::Append)]
    no_extractor: Vec<String>,
    /// Parallel workers (0 = auto)
    #[arg(long, value_name = "N")]
    jobs: Option<usize>,
    /// Print phase and per-extractor timings to stderr after each run
    #[arg(long)]
    timings: bool,
    /// Suppress the summary line
    #[arg(long, short)]
    quiet: bool,
  },
  /// Open the indexed graph in a browser. Ctrl-C stops.
  ///
  /// Change flags (`--files`, `--since`, `--staged`, `--working-tree`,
  /// `--stdin`) or `--impact` open the page with an impact overlay.
  #[command(group(
    clap::ArgGroup::new("change")
      .args(["files", "since", "staged", "working_tree", "stdin"])
      .multiple(true)
  ))]
  Visualize {
    /// Repository root
    #[arg(default_value = ".")]
    path: PathBuf,
    /// Workspace yaml: load every repo (additive; single-repo mode is unchanged)
    #[arg(long, value_name = "YAML")]
    workspace: Option<PathBuf>,
    /// Do not open a browser
    #[arg(long)]
    no_open: bool,
    /// Saved `ctxspan impact --format json` output; `-` reads stdin
    #[arg(long, value_name = "JSON", conflicts_with = "change")]
    impact: Option<PathBuf>,
    /// Paths to treat as changed. Repeatable, comma-separated.
    #[arg(long, value_name = "PATH", num_args = 1.., value_delimiter = ',')]
    files: Vec<String>,
    /// Committed changes since REF (git diff REF...HEAD)
    #[arg(long, value_name = "REF")]
    since: Option<String>,
    /// Staged changes (git diff --cached)
    #[arg(long)]
    staged: bool,
    /// Uncommitted changes incl. untracked (git diff HEAD + git ls-files --others)
    #[arg(long)]
    working_tree: bool,
    /// Read one changed path per line from stdin
    #[arg(long)]
    stdin: bool,
    /// Impact traversal depth (default 3, max 5)
    #[arg(long, value_name = "N", requires = "change",
          value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(1..=5))]
    depth: Option<usize>,
    /// Impact page size (default 50, max 500)
    #[arg(long, value_name = "N", requires = "change",
          value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(1..=MAX_IMPACT_LIMIT as u64))]
    limit: Option<usize>,
    /// Include test files in the impact page
    #[arg(long, requires = "change")]
    include_tests: bool,
    /// Path start symbol (name or exact id)
    #[arg(long, value_name = "NAME", requires = "to")]
    from: Option<String>,
    /// Path end symbol (name or exact id)
    #[arg(long, value_name = "NAME", requires = "from")]
    to: Option<String>,
    /// Edge kinds on the path (comma-separated, uppercase; repeatable)
    #[arg(long = "kinds", value_name = "LIST", num_args = 1.., value_delimiter = ',',
          requires = "from")]
    kinds: Vec<String>,
    /// Path follows outgoing edges (out), incoming (in), or both
    #[arg(long, value_enum, default_value_t = PathDirectionArg::Out, requires = "from")]
    direction: PathDirectionArg,
    /// Maximum path length in hops (default 8, max 12)
    #[arg(long = "path-hops", default_value_t = DEFAULT_PATH_HOPS, requires = "from",
          value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(1..=MAX_PATH_HOPS as u64))]
    path_hops: usize,
    /// Select this symbol and embed its callers
    #[arg(long, value_name = "NAME")]
    callers: Option<String>,
    /// Callers depth (1 = direct, 2 = two hops)
    #[arg(long = "callers-depth", default_value_t = 1, requires = "callers",
          value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(1..=2))]
    callers_depth: usize,
  },
  /// Find a symbol by name (falls back to substring matching)
  Find {
    name: String,
    /// Force case-insensitive substring matching on id and name
    #[arg(long)]
    contains: bool,
    /// Workspace yaml: search every repo in it (same as `impact --workspace`)
    #[arg(long, value_name = "PATH")]
    workspace: Option<PathBuf>,
  },
  /// Same topic, route, or env id across loaded graphs. Does not merge databases.
  Shared {
    name: String,
    /// Workspace yaml: compare every repo in it (same as `impact --workspace`)
    #[arg(long, value_name = "PATH")]
    workspace: Option<PathBuf>,
  },
  /// IMPORTS that cross a pkg, crate, or mod boundary
  Boundaries {
    name: String,
    /// Skip this many entries (each page is 50)
    #[arg(long, default_value_t = 0)]
    offset: usize,
  },
  /// List callers of a function
  Callers { name: String },
  /// List callees of a function
  Callees { name: String },
  /// List all references to a symbol
  References { name: String },
  /// Explain one node: static edges with provenance, a fixed `why` per edge, and known extractor blind spots
  Explain {
    name: String,
    /// Print the stable JSON contract instead of the human summary
    #[arg(long)]
    json: bool,
  },
  /// Show graph statistics
  Stats,
  /// Coverage holes: unhandled routes, unread tables, unresolved gql
  Coverage {
    /// Include holes in test files/specs (default: excluded)
    #[arg(long)]
    include_tests: bool,
  },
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
    /// Edge kind filter (repeatable; default: READS, WRITES, CALLS, IMPORTS, EXTENDS, IMPLEMENTS, HANDLES, RENDERS, USES_HOOK, RESOLVES, PUBLISHES, CONSUMES, BINDS)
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
  /// Context package from anchors in text (empty stdout if none resolve)
  Span {
    /// Message text
    #[arg(long)]
    text: Option<String>,
    /// Message text, same as --text
    text_pos: Option<String>,
    /// Maximum nodes in the package
    #[arg(long, default_value_t = DEFAULT_SPAN_BUDGET)]
    budget: usize,
  },
  /// What a change may affect: changed files → routes, data, env, topics
  Impact {
    /// Workspace yaml: cross-repo links (impact crosses service boundaries)
    #[arg(long, value_name = "PATH")]
    workspace: Option<PathBuf>,
    /// Workspace repo name for the changed paths (default: infer from cwd)
    #[arg(long, value_name = "NAME")]
    repo: Option<String>,
    /// Do not traverse workspace links (local impact only)
    #[arg(long)]
    no_cross_repo: bool,
    /// Keep the on-disk workspace artifact instead of rebuilding live when it is stale
    #[arg(long)]
    no_refresh: bool,
    /// Paths to treat as changed (repo-relative, absolute, or ./…). Repeatable, comma-separated.
    #[arg(long, value_name = "PATH", num_args = 1.., value_delimiter = ',')]
    files: Vec<String>,
    /// Committed changes since REF (git diff REF...HEAD)
    #[arg(long, value_name = "REF")]
    since: Option<String>,
    /// Staged changes (git diff --cached)
    #[arg(long)]
    staged: bool,
    /// Uncommitted changes incl. untracked (git diff HEAD + git ls-files --others)
    #[arg(long)]
    working_tree: bool,
    /// Read one path per line from stdin
    #[arg(long)]
    stdin: bool,
    /// Traversal depth in hops (default 3, max 5)
    #[arg(long, default_value_t = DEFAULT_IMPACT_DEPTH)]
    depth: usize,
    /// Maximum affected nodes to print (default 50, max 500)
    #[arg(long, default_value_t = DEFAULT_LIMIT)]
    limit: usize,
    /// Include test files (*.spec.*, *.test.*, tests/, __tests__/, __mocks__/)
    #[arg(long)]
    include_tests: bool,
    /// Output format
    #[arg(long, value_enum, default_value_t = ImpactFormat::Text)]
    format: ImpactFormat,
    /// Exit with code 3 when any affected node matches (repeatable, comma-separated).
    /// Levels: critical|high|medium|low (matched when severity >= level).
    /// Kinds/families: api|route|gql|data|table|column|collection|ch_table|ch_column|
    /// infra|env|topic|queue|exchange|component|hook.
    #[arg(long = "fail-on", value_name = "GATE", value_delimiter = ',', num_args = 1..)]
    fail_on: Vec<FailOnGate>,
  },
  /// Run MCP server (stdio)
  Serve {
    /// Workspace yaml: load all repos and enable cross-repo impact by default
    #[arg(long, value_name = "PATH")]
    workspace: Option<PathBuf>,
  },
  /// Workspace of repositories: cross-repo links for `impact`
  Workspace {
    /// Workspace yaml (default: walk-up ctxspan.workspace.yaml)
    #[arg(long, value_name = "PATH", global = true)]
    workspace: Option<PathBuf>,
    #[command(subcommand)]
    command: WorkspaceCommand,
  },
  /// Compare graph against a golden JSON file
  Check { file: PathBuf },
}

#[derive(Subcommand)]
pub enum ExtractorsCommand {
  /// Show registered extractors, their phase, options and why they are (not) enabled
  List {
    /// Machine-readable JSON on stdout
    #[arg(long)]
    json: bool,
    /// Include disabled extractors as rows
    #[arg(long)]
    all: bool,
    /// Preview this allowlist instead of the config
    #[arg(long = "extractors", value_name = "LIST", value_delimiter = ',', action = clap::ArgAction::Append, conflicts_with = "no_extractor")]
    extractors: Vec<String>,
    /// Preview this exclusion (repeatable)
    #[arg(long = "no-extractor", value_name = "NAME", action = clap::ArgAction::Append)]
    no_extractor: Vec<String>,
  },
}

#[derive(Subcommand)]
pub enum WorkspaceCommand {
  /// Write a minimal ctxspan.workspace.yaml (requires --repo NAME=PATH)
  Init {
    /// Repository as NAME=PATH (repeatable)
    #[arg(long = "repo", value_name = "NAME=PATH")]
    repos: Vec<String>,
    /// Overwrite an existing workspace file
    #[arg(long, short)]
    force: bool,
  },
  /// Build and write `.ctxspan/workspace.json` from the current graphs
  Link {
    /// Machine-readable JSON on stdout
    #[arg(long)]
    json: bool,
    /// Print the artifact without writing it
    #[arg(long)]
    no_write: bool,
    /// Only print links of this kind (artifact stays complete)
    #[arg(long, value_name = "KIND")]
    kind: Option<String>,
  },
  /// Show the workspace artifact (read-only; resolves live when missing/stale)
  List {
    /// Machine-readable JSON on stdout
    #[arg(long)]
    json: bool,
    /// Only show links of this kind
    #[arg(long, value_name = "KIND")]
    kind: Option<String>,
  },
  /// Validate the workspace yaml, repos, graph databases, and staleness
  Validate {
    /// Machine-readable JSON on stdout
    #[arg(long)]
    json: bool,
  },
  /// Remove an explicit link or suppress an automatic one, then relink
  Remove {
    /// Link kind (topic, env, http, data, package, queue, exchange, rabbit, route)
    #[arg(long, value_name = "KIND")]
    kind: String,
    /// Link id, e.g. `env:USER_REGION`
    #[arg(long, value_name = "ID")]
    id: String,
    /// Only remove/suppress links from this workspace repo
    #[arg(long, value_name = "NAME")]
    from: Option<String>,
    /// Only remove/suppress links to this workspace repo
    #[arg(long, value_name = "NAME")]
    to: Option<String>,
    /// Print what would change without writing the yaml or artifact
    #[arg(long)]
    dry_run: bool,
  },
}

/// `ctxspan index` in a repo that has no `.ctxspan/` yet creates it.
/// An explicit path is left alone: the graph is still discovered from the working directory.
fn ensure_index_repo(path: &Path, cwd: &Path, json: bool, quiet: bool) -> Result<()> {
  if path.as_os_str() != "." {
    return Ok(());
  }
  if find_repo_root_with_ctxspan(cwd).is_some() {
    return Ok(());
  }
  let home = Config::init_at(cwd, false)?;
  if quiet {
    return Ok(());
  }
  let message = format!("Created {CTXSPAN_DIR}/ (home config: {})", home.display());
  if json {
    eprintln!("{message}");
  } else {
    println!("{message}");
  }
  Ok(())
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

struct IndexSettings {
  ignore: Vec<String>,
  incremental: bool,
  /// `index.jobs` from the repo config; `None`/`0` = auto.
  jobs: Option<usize>,
  /// home (when present) then repo; only `extractors` is layered.
  layers: Vec<(PathBuf, ExtractorsConfig)>,
}

fn load_index_settings(meta: &GraphMeta) -> Result<IndexSettings> {
  let mut layers = Vec::new();
  let home = home_config_path();
  if home.is_file() && !same_path(&home, &meta.config) {
    layers.push((home.clone(), Config::load(&home)?.extractors));
  }
  let top = if meta.config.is_file() {
    Config::load(&meta.config)?
  } else {
    Config::template()
  };
  layers.push((meta.config.clone(), top.extractors.clone()));
  Ok(IndexSettings {
    ignore: top.ignore,
    incremental: top.index.incremental,
    jobs: top.index.jobs,
    layers,
  })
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
    Command::Setup {
      host,
      project,
      dry_run,
      force,
      print,
    } => crate::setup::run_setup(crate::setup::SetupOptions {
      hosts: host.clone(),
      project: *project,
      dry_run: *dry_run,
      force: *force,
      print: *print,
    }),
    Command::Doctor { json } => {
      if !cli.config.is_empty() {
        bail!(
          "doctor does not support --config; run it from the repository (walk-up finds .ctxspan/)"
        );
      }
      crate::doctor::run_doctor(*json)
    }
    Command::Extractors { command } => crate::extractors_cmd::run(&cwd, &cli.config, command),
    Command::Upgrade { check, force } => crate::upgrade::run_upgrade(*check, *force),
    other => {
      if cli.config.is_empty() {
        if let Command::Index {
          path, json, quiet, ..
        } = other
        {
          ensure_index_repo(path, &cwd, *json, *quiet)?;
        } else if let Command::Watch { path, quiet, .. } = other {
          ensure_index_repo(path, &cwd, false, *quiet)?;
        } else if let Command::Visualize {
          path, workspace, ..
        } = other
        {
          if workspace.is_none() {
            ensure_index_repo(path, &cwd, false, false)?;
          }
        }
      }
      if let Command::Workspace { workspace, command } = other {
        return crate::workspace::run_workspace(&cwd, workspace.as_deref(), command);
      }
      let requested_workspace = match other {
        Command::Impact { workspace, .. } => workspace.clone(),
        Command::Serve { workspace } => workspace.clone(),
        Command::Shared { workspace, .. } => workspace.clone(),
        Command::Find { workspace, .. } => workspace.clone(),
        Command::Visualize { workspace, .. } => workspace.clone(),
        _ => None,
      };
      let workspace_session = match &requested_workspace {
        Some(path) => {
          let (workspace_metas, config, config_path) = MultiGraph::open_workspace(&cwd, path)?;
          if !cli.config.is_empty() {
            let explicit = resolve_metas(&cli.config, &cwd)?;
            let mut left: Vec<PathBuf> = explicit.iter().map(|meta| meta.root.clone()).collect();
            let mut right: Vec<PathBuf> = workspace_metas
              .iter()
              .map(|meta| meta.root.clone())
              .collect();
            left.sort();
            right.sort();
            if left != right {
              bail!(
                "--config does not match workspace repos ({} repo(s) in --config, {} in workspace)",
                left.len(),
                right.len()
              );
            }
          }
          Some((workspace_metas, config, config_path))
        }
        None => None,
      };
      let metas = match &workspace_session {
        Some((workspace_metas, _, _)) => workspace_metas.clone(),
        None => resolve_metas(&cli.config, &cwd)?,
      };
      match other {
        Command::Init { .. }
        | Command::Setup { .. }
        | Command::Doctor { .. }
        | Command::Extractors { .. }
        | Command::Upgrade { .. }
        | Command::Workspace { .. } => {
          unreachable!()
        }
        Command::Index {
          path,
          force,
          extractors,
          no_extractor,
          jobs,
          timings,
          json,
          quiet,
          progress,
          no_progress,
        } => {
          let meta = require_single_meta(&metas, "index")?;
          let overrides = registry::Overrides {
            extractors: extractors.clone(),
            no_extractor: no_extractor.clone(),
          };
          let mode = if *no_progress {
            ProgressMode::Never
          } else {
            progress
              .map(ProgressMode::from)
              .unwrap_or(ProgressMode::Auto)
          };
          run_index(
            meta,
            path,
            IndexRunOptions {
              force: *force,
              jobs: *jobs,
              timings: *timings,
              json: *json,
              quiet: *quiet,
              progress: mode,
            },
            &overrides,
          )
        }
        Command::Watch {
          path,
          extractors,
          no_extractor,
          jobs,
          timings,
          quiet,
        } => {
          let meta = require_single_meta(&metas, "watch")?;
          let overrides = registry::Overrides {
            extractors: extractors.clone(),
            no_extractor: no_extractor.clone(),
          };
          run_watch(
            meta,
            path,
            IndexRunOptions {
              force: false,
              jobs: *jobs,
              timings: *timings,
              json: false,
              quiet: *quiet,
              progress: ProgressMode::Never,
            },
            &overrides,
          )
        }
        Command::Visualize {
          no_open,
          workspace,
          impact,
          files,
          since,
          staged,
          working_tree,
          stdin,
          depth,
          limit,
          include_tests,
          from,
          to,
          kinds,
          direction,
          path_hops,
          callers,
          callers_depth,
          ..
        } => {
          let meta = if workspace.is_some() {
            &metas[0]
          } else {
            require_single_meta(&metas, "visualize")?
          };
          crate::visualize::run_visualize(
            meta,
            &cwd,
            crate::visualize::VisualizeOptions {
              no_open: *no_open,
              workspace: workspace.clone(),
              saved_impact: impact.clone(),
              files: files.clone(),
              since: since.clone(),
              staged: *staged,
              working_tree: *working_tree,
              stdin: *stdin,
              impact_depth: depth.unwrap_or(DEFAULT_IMPACT_DEPTH),
              impact_limit: limit.unwrap_or(DEFAULT_LIMIT),
              include_tests: *include_tests,
              from: from.clone(),
              to: to.clone(),
              kinds: kinds.clone(),
              direction: *direction,
              path_hops: *path_hops,
              callers: callers.clone(),
              callers_depth: *callers_depth,
            },
          )
        }
        Command::Check { file } => {
          let meta = require_single_meta(&metas, "check")?;
          run_check(meta, file)
        }
        Command::Find {
          name,
          contains,
          workspace: _,
        } => run_find(&metas, name, *contains),
        Command::Shared { name, workspace: _ } => run_shared(&metas, name),
        Command::Boundaries { name, offset } => run_boundaries(&metas, name, *offset),
        Command::Callers { name } => run_callers(&metas, name),
        Command::Callees { name } => run_callees(&metas, name),
        Command::References { name } => run_references(&metas, name),
        Command::Explain { name, json } => run_explain(&metas, name, *json),
        Command::Stats => run_stats(&metas),
        Command::Coverage { include_tests } => run_coverage(&metas, *include_tests),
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
        Command::Span {
          text,
          text_pos,
          budget,
        } => run_span(&metas, text, text_pos, *budget),
        Command::Impact {
          workspace,
          repo,
          no_cross_repo,
          no_refresh,
          files,
          since,
          staged,
          working_tree,
          stdin,
          depth,
          limit,
          include_tests,
          format,
          fail_on,
        } => {
          if repo.is_some() && workspace.is_none() {
            bail!("--repo requires --workspace");
          }
          run_impact(
            &metas,
            &cwd,
            workspace_session
              .as_ref()
              .map(|(_, config, path)| (config, path.as_path())),
            repo.as_deref(),
            !*no_cross_repo,
            !*no_refresh,
            files,
            since.as_deref(),
            *staged,
            *working_tree,
            *stdin,
            *depth,
            *limit,
            *include_tests,
            *format,
            fail_on,
          )
        }
        Command::Serve { .. } => {
          let workspace = workspace_session.map(|(_, config, path)| (config, path));
          ctxspan_mcp::serve_metas_with_workspace(metas, workspace)
        }
      }
    }
  }
}

fn open_graphs(metas: &[GraphMeta]) -> Result<MultiGraph> {
  MultiGraph::open_metas(metas.to_vec())
}

fn print_answer(graphs: &mut MultiGraph, value: &impl serde::Serialize) -> Result<()> {
  println!("{}", graphs.answer_json(None, value)?);
  Ok(())
}

fn run_find(metas: &[GraphMeta], name: &str, contains: bool) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  let mode = if contains {
    FindMode::Contains
  } else {
    FindMode::Auto
  };
  let found = graphs.find_with_mode(name, DEFAULT_LIMIT, None, mode)?;
  print_answer(&mut graphs, &found)
}

fn run_shared(metas: &[GraphMeta], name: &str) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  let shared = graphs.shared(name, DEFAULT_LIMIT, None)?;
  print_answer(&mut graphs, &shared)
}

fn run_boundaries(metas: &[GraphMeta], name: &str, offset: usize) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  let boundaries = graphs.boundaries(name, DEFAULT_LIMIT, offset, None)?;
  print_answer(&mut graphs, &boundaries)
}

fn run_callers(metas: &[GraphMeta], name: &str) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  let callers = graphs.callers(name, DEFAULT_LIMIT, None)?;
  print_answer(&mut graphs, &callers)
}

fn run_callees(metas: &[GraphMeta], name: &str) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  let callees = graphs.callees(name, DEFAULT_LIMIT, None)?;
  print_answer(&mut graphs, &callees)
}

fn run_references(metas: &[GraphMeta], name: &str) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  let references = graphs.references(name, DEFAULT_LIMIT, None)?;
  print_answer(&mut graphs, &references)
}

fn explain_location(path: Option<&str>, line: Option<u32>) -> String {
  match (path, line) {
    (Some(path), Some(line)) => format!("{path}:{line}"),
    (Some(path), None) => path.to_owned(),
    _ => String::new(),
  }
}

fn explain_root_suffix(root: Option<&str>) -> String {
  root
    .map(|root| format!("  root: {root}"))
    .unwrap_or_default()
}

fn explain_node_line(
  id: &str,
  kind: &str,
  path: Option<&str>,
  line: Option<u32>,
  root: Option<&str>,
) -> String {
  let location = explain_location(path, line);
  if location.is_empty() {
    format!("{id}  {kind}{}", explain_root_suffix(root))
  } else {
    format!("{id}  {kind}  {location}{}", explain_root_suffix(root))
  }
}

fn print_explain_edges(
  title: &str,
  edges: &[ctxspan_core::ExplainEdge],
  total: usize,
  root: Option<&str>,
) {
  if total == 0 {
    println!("{title} (0)");
    println!("  (none)");
    return;
  }
  if total > edges.len() {
    println!("{title} ({} of {})", edges.len(), total);
  } else {
    println!("{title} ({total})");
  }
  for edge in edges {
    println!(
      "  {}  {}  {}{}",
      edge.edge.edge_kind,
      edge.edge.id,
      explain_location(edge.edge.path.as_deref(), None),
      explain_root_suffix(root)
    );
    let provenance = edge.edge.provenance.as_ref();
    let extractor = provenance
      .map(|p| p.extractor.as_str())
      .unwrap_or("(unknown extractor)");
    let evidence = match provenance.and_then(|p| p.file.as_deref()) {
      Some(file) => explain_location(Some(file), provenance.and_then(|p| p.line)),
      None => "(no evidence file)".to_owned(),
    };
    println!(
      "          {evidence}  {extractor}  {:.2}",
      edge.edge.confidence
    );
    println!("          why: {}", edge.why);
  }
}

fn print_explain_human(response: &ctxspan_core::ExplainResponse) {
  let root = response.node.as_ref().and_then(|node| node.root.as_deref());
  if let Some(node) = &response.node {
    println!(
      "{}",
      explain_node_line(
        &node.id,
        &node.kind,
        node.path.as_deref(),
        node.line,
        node.root.as_deref()
      )
    );
  }

  match response.symbol.status.as_str() {
    "not_found" => {
      println!("not found: {}", response.symbol.symbol);
    }
    "ambiguous" => {
      println!(
        "ambiguous: {} - {} candidates",
        response.symbol.symbol,
        response.symbol.candidates.len()
      );
      for candidate in &response.symbol.candidates {
        println!(
          "  {}",
          explain_node_line(
            &candidate.id,
            &candidate.kind,
            candidate.path.as_deref(),
            candidate.line,
            candidate.root.as_deref()
          )
        );
      }
    }
    "no_edges" => {
      println!();
      println!("no static edges");
    }
    _ => {
      println!();
      print_explain_edges(
        "incoming",
        &response.incoming,
        response.incoming_total,
        root,
      );
      println!();
      print_explain_edges(
        "outgoing",
        &response.outgoing,
        response.outgoing_total,
        root,
      );
      if let Some(edge) = &response.defined_by {
        let provenance = edge.provenance.as_ref();
        let extractor = provenance
          .map(|p| p.extractor.as_str())
          .unwrap_or("(unknown extractor)");
        let mut parts = vec![edge.id.clone()];
        if let Some(path) = edge.path.as_deref() {
          parts.push(path.to_owned());
        }
        parts.push(extractor.to_owned());
        parts.push(format!("{:.2}", edge.confidence));
        println!();
        println!(
          "defined by: {}{}",
          parts.join("  "),
          explain_root_suffix(root)
        );
      }
      if let Some(note) = &response.unlinked {
        println!();
        println!("unlinked: {note}");
      }
    }
  }

  println!();
  println!("known blind spots");
  if response.extractors.is_empty() {
    println!("  (none)");
  }
  for note in &response.extractors {
    let detail = if note.basis == "edges" {
      let suffix = if note.edges == 1 { "" } else { "s" };
      format!("{} edge{suffix}", note.edges)
    } else {
      "node kind only".to_owned()
    };
    let doc = note.doc.as_deref().unwrap_or("no documented blind spots");
    println!("  {} ({detail}, {doc})", note.name);
    for limitation in &note.limitations {
      println!("    - {limitation}");
    }
  }

  if let Some(next_step) = &response.symbol.next_step {
    println!();
    println!("next: {next_step}");
  }
  println!();
  println!("advisory: {}", response.advisory);
}

fn run_explain(metas: &[GraphMeta], name: &str, json: bool) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  let response = graphs.explain(name, DEFAULT_LIMIT, None)?;
  if json {
    print_answer(&mut graphs, &response)
  } else {
    print_explain_human(&response);
    Ok(())
  }
}

fn run_stats(metas: &[GraphMeta]) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  let stats = graphs.stats(None)?;
  print_answer(&mut graphs, &stats)
}

fn run_coverage(metas: &[GraphMeta], include_tests: bool) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  let coverage = graphs.coverage_with_test_policy(DEFAULT_LIMIT, None, include_tests)?;
  print_answer(&mut graphs, &coverage)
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
  let neighbors = graphs.neighbors(name, depth, kinds, DEFAULT_LIMIT, None)?;
  print_answer(&mut graphs, &neighbors)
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
  let blast = graphs.blast_radius(name, depth, kinds, DEFAULT_LIMIT, None)?;
  print_answer(&mut graphs, &blast)
}

fn run_env_usage(metas: &[GraphMeta], name: &str) -> Result<()> {
  let mut graphs = open_graphs(metas)?;
  let usage = graphs.env_usage(name, DEFAULT_LIMIT, None)?;
  print_answer(&mut graphs, &usage)
}

fn span_text(flag: &Option<String>, positional: &Option<String>) -> Result<String> {
  match (flag, positional) {
    (Some(_), Some(_)) => {
      bail!("pass message text either as --text or as an argument, not both")
    }
    (Some(text), None) | (None, Some(text)) => Ok(text.clone()),
    (None, None) => Ok(String::new()),
  }
}

fn run_span(
  metas: &[GraphMeta],
  text: &Option<String>,
  text_pos: &Option<String>,
  budget: usize,
) -> Result<()> {
  let text = span_text(text, text_pos)?;
  if budget == 0 || budget > MAX_SPAN_BUDGET {
    bail!("span budget {budget} is outside 1..={MAX_SPAN_BUDGET}");
  }
  if extract_anchors(&text).is_empty() {
    return Ok(());
  }
  let mut graphs = open_graphs(metas)?;
  match graphs.span(&text, budget, None)? {
    Some(package) => print_answer(&mut graphs, &package),
    None => {
      let mark = graphs.freshness(None)?;
      if mark.stale {
        println!("{}", graphs.answer_json(None, &serde_json::json!({}))?);
      }
      Ok(())
    }
  }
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
  let route = graphs.route_to_data(name, depth, kinds, DEFAULT_LIMIT, None)?;
  print_answer(&mut graphs, &route)
}

#[allow(clippy::too_many_arguments)]
fn run_impact(
  metas: &[GraphMeta],
  cwd: &Path,
  workspace: Option<(&ctxspan_config::workspace::WorkspaceConfig, &Path)>,
  repo: Option<&str>,
  cross_repo: bool,
  refresh: bool,
  files: &[String],
  since: Option<&str>,
  staged: bool,
  working_tree: bool,
  stdin: bool,
  depth: usize,
  limit: usize,
  include_tests: bool,
  format: ImpactFormat,
  fail_on: &[FailOnGate],
) -> Result<()> {
  if depth > MAX_NEIGHBORS_DEPTH {
    bail!("depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}");
  }
  if limit == 0 || limit > MAX_IMPACT_LIMIT {
    bail!("limit {limit} is outside 1..={MAX_IMPACT_LIMIT}");
  }
  let mut graphs = open_graphs(metas)?;
  let mut workspace_query = None;
  let effective_cwd: PathBuf = if let Some((config, config_path)) = workspace {
    graphs.attach_workspace(config.clone(), config_path.to_path_buf())?;
    let root = match repo {
      Some(name) => config
        .repo(name)
        .map(|repo| repo.root.clone())
        .with_context(|| {
          format!("workspace repo `{name}` not found; `ctxspan workspace list` shows the names")
        })?,
      None => cwd.to_path_buf(),
    };
    workspace_query = Some(WorkspaceQuery {
      repo: repo.map(str::to_owned),
      cross_repo,
      refresh,
    });
    root
  } else {
    cwd.to_path_buf()
  };
  let code = crate::impact::run_impact(
    &mut graphs,
    &effective_cwd,
    &ChangeArgs {
      files,
      since,
      staged,
      working_tree,
      stdin,
    },
    depth,
    limit,
    include_tests,
    format,
    fail_on,
    workspace_query.as_ref(),
  )?;
  if code != 0 {
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    std::process::exit(i32::from(code));
  }
  Ok(())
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

#[derive(Debug, Clone, Copy)]
struct IndexRunOptions {
  force: bool,
  /// `None` = auto; `0` also means auto.
  jobs: Option<usize>,
  timings: bool,
  json: bool,
  quiet: bool,
  progress: ProgressMode,
}

fn resolve_jobs(cli: Option<usize>, config: Option<usize>) -> usize {
  let requested = cli
    .or_else(|| {
      std::env::var("CTXSPAN_JOBS")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
    })
    .or(config)
    .unwrap_or(0);
  indexer_jobs(requested)
}

fn indexer_jobs(requested: usize) -> usize {
  ctxspan_core::effective_jobs(requested)
}

fn run_watch(
  meta: &GraphMeta,
  path: &PathBuf,
  options: IndexRunOptions,
  overrides: &registry::Overrides,
) -> Result<()> {
  run_index(meta, path, options, overrides)?;
  let repo_root = if path.as_os_str() == "." {
    meta.root.clone()
  } else {
    fs::canonicalize(path).with_context(|| format!("resolve repository root {}", path.display()))?
  };
  let overrides = overrides.clone();
  crate::watch::watch_loop(&repo_root, || run_index(meta, path, options, &overrides))
}

fn run_index(
  meta: &GraphMeta,
  path: &PathBuf,
  options: IndexRunOptions,
  overrides: &registry::Overrides,
) -> Result<()> {
  let start = Instant::now();

  let settings = load_index_settings(meta)?;
  let repo_root = if path.as_os_str() == "." {
    meta.root.clone()
  } else {
    fs::canonicalize(path).with_context(|| format!("resolve repository root {}", path.display()))?
  };

  let discover_start = Instant::now();
  let plan = indexer::plan(&repo_root, &settings.ignore)?;
  let discover_ms = discover_start.elapsed().as_millis() as u64;
  let graph_path = meta.graph_db.clone();
  if let Some(parent) = graph_path.parent() {
    fs::create_dir_all(parent).ok();
  }
  let jobs = resolve_jobs(options.jobs, settings.jobs);
  let index_options = IndexOptions {
    force: options.force,
    incremental: settings.incremental,
    jobs,
    discover_ms,
  };

  let layers: Vec<registry::Layer<'_>> = settings
    .layers
    .iter()
    .map(|(path, config)| registry::Layer { path, config })
    .collect();
  let outcome = registry::resolve(&layers, overrides)?;
  if !outcome.errors.is_empty() {
    bail!("{}", outcome.errors.join("\n"));
  }
  for warning in &outcome.resolved.warnings {
    eprintln!("warning: {warning}");
  }
  let extractors = registry::extractors(&outcome.resolved);

  let progress_state = Arc::new(ProgressState::new());
  let renderer = index_progress::ProgressRenderer::start(
    progress_state.clone(),
    options.progress.enabled(options.quiet),
  );
  let report = indexer::run_with_progress(
    &plan,
    &extractors,
    &graph_path,
    index_options,
    &outcome.resolved.options,
    Some(progress_state),
  );
  renderer.stop();
  let report = report?;
  let elapsed_ms = report
    .timings
    .total_ms
    .max(start.elapsed().as_millis() as u64);

  if report.partial {
    eprintln!(
      "warning: {}/{} extractors failed ({}); the graph is partial",
      report.failures.len(),
      extractors.len(),
      report
        .failures
        .iter()
        .map(|failure| failure.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
    );
    eprintln!(
      "warning: file hashes were not advanced; fix the extractor and rerun `ctxspan index`"
    );
  }

  if options.timings {
    print_timings(&report.timings);
  }

  if let Some(reason) = report.rebuild_reason {
    if !options.quiet {
      eprintln!("note: {reason} since the last index — the graph was rebuilt from scratch");
    }
  }

  if options.json {
    print_index_json(&report, &repo_root, &graph_path)?;
  } else if !options.quiet {
    println!(
      "Indexed {} files (skipped {}), {} nodes, {} edges in {} ms → {}",
      report.files_indexed,
      report.files_skipped,
      report.nodes,
      report.edges,
      elapsed_ms,
      graph_path.display()
    );
  }
  Ok(())
}

fn print_timings(timings: &ctxspan_core::IndexTimings) {
  eprintln!(
    "timings  discover {}ms  hash {}ms  load {}ms  extract {}ms  write {}ms  total {}ms  jobs {}",
    timings.discover_ms,
    timings.hash_ms,
    timings.load_ms,
    timings.extract_ms,
    timings.write_ms,
    timings.total_ms,
    timings.jobs
  );
  eprintln!(
    "{:<20} {:>6} {:>6} {:>6} {:>8} {:>6}",
    "extractor", "files", "nodes", "edges", "extract", "write"
  );
  for extractor in &timings.extractors {
    eprintln!(
      "{:<20} {:>6} {:>6} {:>6} {:>8} {:>6}",
      extractor.name,
      extractor.files,
      extractor.nodes,
      extractor.edges,
      extractor.extract_ms,
      extractor.write_ms
    );
  }
}

fn print_index_json(
  report: &ctxspan_core::IndexReport,
  repo_root: &Path,
  graph_db: &Path,
) -> Result<()> {
  let failures: Vec<serde_json::Value> = report
    .failures
    .iter()
    .map(|failure| {
      serde_json::json!({
        "name": failure.name,
        "message": failure.message,
        "panicked": failure.panicked,
      })
    })
    .collect();
  let extractors: Vec<serde_json::Value> = report
    .timings
    .extractors
    .iter()
    .map(|extractor| {
      serde_json::json!({
        "name": extractor.name,
        "files": extractor.files,
        "nodes": extractor.nodes,
        "edges": extractor.edges,
        "extract_ms": extractor.extract_ms,
        "write_ms": extractor.write_ms,
      })
    })
    .collect();
  let json = serde_json::json!({
    "schema": "ctxspan.index.v1",
    "root": repo_root.display().to_string(),
    "graph_db": graph_db.display().to_string(),
    "mode": report.mode.as_str(),
    "rebuild_reason": report.rebuild_reason,
    "files_discovered": report.files_discovered,
    "files_indexed": report.files_indexed,
    "files_skipped": report.files_skipped,
    "nodes": report.nodes,
    "edges": report.edges,
    "jobs": report.timings.jobs,
    "partial": report.partial,
    "failures": failures,
    "duration_ms": report.timings.total_ms,
    "phases": {
      "discover_ms": report.timings.discover_ms,
      "hash_ms": report.timings.hash_ms,
      "load_ms": report.timings.load_ms,
      "extract_ms": report.timings.extract_ms,
      "write_ms": report.timings.write_ms,
      "total_ms": report.timings.total_ms,
    },
    "extractors": extractors,
  });
  let text = serde_json::to_string(&json).context("serialize index report")?;
  println!("{text}");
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
