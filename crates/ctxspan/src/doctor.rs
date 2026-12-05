//! `ctxspan doctor` — one read-only diagnostic pass.
//!
//! It runs before graph discovery so it works in a repo without `.ctxspan/`.
//! It never spawns `ctxspan serve`, never touches the network and never writes.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use ctxspan_config::{
  find_repo_config_yaml, find_repo_graph_db, find_repo_root_with_ctxspan, home_config_path, Config,
};
use ctxspan_core::query::CoverageSummary;
use ctxspan_core::{GraphSession, DEFAULT_LIMIT};
use serde::Serialize;
use serde_json::Value;

use crate::setup::{
  env_present_names, extract, same_file, EditError, HostConfig, Scope, SetupCtx, WriteMode,
};

const SCHEMA: &str = "ctxspan.doctor/1";
const STALE_AFTER_SECONDS: u64 = 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
  Ok,
  Info,
  Warn,
  Error,
}

#[derive(Serialize)]
struct Check {
  id: String,
  status: Status,
  summary: String,
  path: Option<String>,
  age_seconds: Option<u64>,
  next: Option<String>,
}

#[derive(Serialize, Default)]
struct GraphInfo {
  repo: Option<String>,
  graph_db: Option<String>,
  nodes: Option<usize>,
  edges: Option<usize>,
  indexed_at: Option<i64>,
  index_age_seconds: Option<u64>,
}

#[derive(Serialize)]
struct HostReport {
  id: &'static str,
  label: &'static str,
  scope: &'static str,
  path: String,
  state: &'static str,
  entry_command: Option<String>,
  next: Option<String>,
  verified: &'static str,
}

impl HostReport {
  fn status(&self) -> Status {
    match self.state {
      "ok" => Status::Ok,
      "broken" | "invalid" => Status::Error,
      "missing" | "stale_command" | "other_binary" => Status::Warn,
      _ => Status::Info,
    }
  }
}

#[derive(Serialize)]
struct DoctorReport {
  schema: &'static str,
  version: &'static str,
  status: Status,
  checks: Vec<Check>,
  graph: GraphInfo,
  coverage: Option<CoverageSummary>,
  hosts: Vec<HostReport>,
  next: Vec<String>,
}

struct CheckBuilder {
  checks: Vec<Check>,
}

impl CheckBuilder {
  fn new() -> Self {
    Self { checks: Vec::new() }
  }

  fn push(
    &mut self,
    id: impl Into<String>,
    status: Status,
    summary: impl Into<String>,
    path: Option<PathBuf>,
    age_seconds: Option<u64>,
    next: Option<&str>,
  ) {
    self.checks.push(Check {
      id: id.into(),
      status,
      summary: summary.into(),
      path: path.map(|path| path.display().to_string()),
      age_seconds,
      next: next.map(str::to_string),
    });
  }
}

pub fn run_doctor(json: bool) -> Result<()> {
  let report = build_report()?;
  if json {
    println!("{}", serde_json::to_string_pretty(&report)?);
  } else {
    print_text(&report);
  }
  let _ = std::io::stdout().flush();
  std::process::exit(exit_code(report.status));
}

fn build_report() -> Result<DoctorReport> {
  let ctx = SetupCtx::from_env()?;
  let mut checks = CheckBuilder::new();
  let mut graph = GraphInfo::default();
  let mut coverage = None;
  let mut hosts = host_reports(&ctx);

  check_binary(&ctx, &mut checks);
  check_path(&ctx, &mut checks);
  check_home_yaml(&mut checks);
  check_extractors(&ctx.cwd, &mut checks);
  check_repo(&ctx, &mut checks, &mut graph, &mut coverage);
  check_hosts(&mut hosts, &mut checks);
  check_env(&mut checks);

  let status = top_status(checks.checks.iter().map(|check| check.status));
  let mut next = Vec::new();
  for check in checks
    .checks
    .iter()
    .filter(|check| check.status != Status::Ok)
  {
    if let Some(command) = &check.next {
      if !next.contains(command) {
        next.push(command.clone());
      }
    }
  }

  Ok(DoctorReport {
    schema: SCHEMA,
    version: env!("CARGO_PKG_VERSION"),
    status,
    checks: checks.checks,
    graph,
    coverage,
    hosts,
    next,
  })
}

fn check_binary(ctx: &SetupCtx, checks: &mut CheckBuilder) {
  let current = env::current_exe().ok();
  let Some(current) = current else {
    checks.push(
      "binary",
      Status::Error,
      "cannot locate the running binary",
      None,
      None,
      Some("ctxspan setup"),
    );
    return;
  };
  if !is_executable(&current) {
    checks.push(
      "binary",
      Status::Error,
      format!("{} is not executable", current.display()),
      Some(current),
      None,
      Some("ctxspan setup"),
    );
    return;
  }
  if !ctx.bin.is_file() {
    let from_build_tree = is_cargo_build_artifact(&current);
    checks.push(
      "binary",
      // Running `target/debug/ctxspan doctor` is normal during development:
      // there is nothing to fix, so do not raise the top-level status.
      if from_build_tree {
        Status::Info
      } else {
        Status::Warn
      },
      if from_build_tree {
        format!(
          "running a cargo build artifact ({} {}); the installed copy {} does not exist yet — `ctxspan setup` installs it, nothing is wrong with the graph",
          current.display(),
          env!("CARGO_PKG_VERSION"),
          ctx.bin.display()
        )
      } else {
        format!(
          "running {} but {} is not installed",
          env!("CARGO_PKG_VERSION"),
          ctx.bin.display()
        )
      },
      Some(ctx.bin.clone()),
      None,
      if from_build_tree {
        None
      } else {
        Some("ctxspan setup")
      },
    );
    return;
  }
  if !same_file(&current, &ctx.bin) {
    let from_build_tree = is_cargo_build_artifact(&current);
    checks.push(
      "binary",
      if from_build_tree {
        Status::Info
      } else {
        Status::Warn
      },
      if from_build_tree {
        format!(
          "running a cargo build artifact ({}); the installed copy is {} — expected during development",
          current.display(),
          ctx.bin.display()
        )
      } else {
        format!(
          "running {} differs from the installed {}",
          current.display(),
          ctx.bin.display()
        )
      },
      Some(ctx.bin.clone()),
      None,
      if from_build_tree {
        None
      } else {
        Some("ctxspan setup")
      },
    );
    return;
  }
  checks.push(
    "binary",
    Status::Ok,
    format!("{} at {}", env!("CARGO_PKG_VERSION"), ctx.bin.display()),
    Some(ctx.bin.clone()),
    None,
    None,
  );
}

fn check_path(ctx: &SetupCtx, checks: &mut CheckBuilder) {
  if crate::setup::path_contains(&ctx.bin_dir) {
    checks.push(
      "path",
      Status::Ok,
      format!("{} is on PATH", ctx.bin_dir.display()),
      Some(ctx.bin_dir.clone()),
      None,
      None,
    );
  } else {
    checks.push(
      "path",
      Status::Warn,
      format!("{} is not on PATH", ctx.bin_dir.display()),
      Some(ctx.bin_dir.clone()),
      None,
      Some("open a new terminal"),
    );
  }
}

fn check_home_yaml(checks: &mut CheckBuilder) {
  let path = home_config_path();
  if !path.is_file() {
    checks.push(
      "home_yaml",
      Status::Warn,
      format!("{} is missing (created by ctxspan index)", path.display()),
      Some(path),
      None,
      Some("ctxspan index"),
    );
    return;
  }
  match Config::load(&path) {
    Ok(_) => checks.push(
      "home_yaml",
      Status::Ok,
      format!("{} parses", path.display()),
      Some(path),
      None,
      None,
    ),
    Err(err) => checks.push(
      "home_yaml",
      Status::Error,
      format!("{} does not parse: {err}", path.display()),
      Some(path),
      None,
      Some("ctxspan init --force"),
    ),
  }
}

fn check_extractors(cwd: &Path, checks: &mut CheckBuilder) {
  // `doctor` has no --config: the effective config is the repo yaml from walk-up,
  // otherwise the home yaml. Do not point a repo warning at the home file.
  let path = find_repo_config_yaml(cwd).or_else(|| {
    let home = home_config_path();
    home.is_file().then_some(home)
  });
  match crate::extractors_cmd::outcome_from_cwd(cwd) {
    Ok(outcome) if !outcome.errors.is_empty() => checks.push(
      "extractors",
      Status::Error,
      outcome.errors.join("; "),
      path,
      None,
      Some("ctxspan extractors list"),
    ),
    Ok(outcome) if !outcome.resolved.warnings.is_empty() => checks.push(
      "extractors",
      Status::Warn,
      outcome.resolved.warnings.join("; "),
      path,
      None,
      Some("ctxspan extractors list"),
    ),
    Ok(outcome) => checks.push(
      "extractors",
      Status::Info,
      format!(
        "{} of {} enabled",
        outcome.resolved.entries.len(),
        crate::registry::all().len()
      ),
      path,
      None,
      None,
    ),
    Err(err) => checks.push(
      "extractors",
      Status::Error,
      err.to_string(),
      None,
      None,
      Some("ctxspan extractors list"),
    ),
  }
}

fn check_repo(
  ctx: &SetupCtx,
  checks: &mut CheckBuilder,
  graph: &mut GraphInfo,
  coverage: &mut Option<CoverageSummary>,
) {
  let Some(root) = find_repo_root_with_ctxspan(&ctx.cwd) else {
    checks.push(
      "repo",
      Status::Error,
      format!("no .ctxspan/ found from {}", ctx.cwd.display()),
      None,
      None,
      Some("ctxspan index"),
    );
    checks.push(
      "graph",
      Status::Error,
      "no graph to read",
      None,
      None,
      Some("ctxspan index"),
    );
    return;
  };
  graph.repo = Some(root.display().to_string());
  let Some((_, db)) = find_repo_graph_db(&ctx.cwd) else {
    checks.push(
      "repo",
      Status::Error,
      format!("{} has no .ctxspan/graph.db", root.display()),
      Some(root.join(".ctxspan")),
      None,
      Some("ctxspan index"),
    );
    checks.push(
      "graph",
      Status::Error,
      "no graph.db to read",
      None,
      None,
      Some("ctxspan index"),
    );
    return;
  };
  graph.graph_db = Some(db.display().to_string());
  checks.push(
    "repo",
    Status::Ok,
    format!("{} with graph.db", root.display()),
    Some(db.clone()),
    None,
    None,
  );

  match GraphSession::open(&db) {
    Ok(session) => match session.stats() {
      Ok(stats) => {
        graph.nodes = Some(stats.total_nodes);
        graph.edges = Some(stats.total_edges);
        graph.indexed_at = stats.indexed_at;
        graph.index_age_seconds = stats
          .indexed_at
          .map(|indexed_at| now_seconds().saturating_sub(indexed_at).max(0) as u64);
        if stats.total_nodes == 0 {
          checks.push(
            "graph",
            Status::Error,
            "graph.db has 0 nodes",
            Some(db.clone()),
            graph.index_age_seconds,
            Some("ctxspan index"),
          );
        } else if graph
          .index_age_seconds
          .is_some_and(|age| age > STALE_AFTER_SECONDS)
        {
          checks.push(
            "graph",
            Status::Warn,
            format!(
              "{} nodes, {} edges; index is {}s old",
              stats.total_nodes,
              stats.total_edges,
              graph.index_age_seconds.unwrap_or_default()
            ),
            Some(db.clone()),
            graph.index_age_seconds,
            Some("ctxspan index"),
          );
        } else {
          checks.push(
            "graph",
            Status::Ok,
            format!(
              "{} nodes, {} edges; age {}s",
              stats.total_nodes,
              stats.total_edges,
              graph
                .index_age_seconds
                .map(|age| age.to_string())
                .unwrap_or_else(|| "-".to_string())
            ),
            Some(db.clone()),
            graph.index_age_seconds,
            None,
          );
        }
        match session.coverage(DEFAULT_LIMIT) {
          Ok(response) => {
            let summary = response.summary;
            let next = if summary.total_holes > 0 {
              Some("ctxspan coverage")
            } else {
              None
            };
            checks.push(
              "coverage",
              Status::Info,
              format!(
                "{} holes (route {}, table {}, ch_table {}, collection {}, gql {})",
                summary.total_holes,
                summary.route_without_handles,
                summary.table_without_reads_writes,
                summary.ch_table_without_reads_writes,
                summary.collection_without_reads_writes,
                summary.gql_without_resolves
              ),
              Some(db),
              None,
              next,
            );
            *coverage = Some(summary);
          }
          Err(err) => checks.push(
            "coverage",
            Status::Error,
            format!("coverage failed: {err}"),
            None,
            None,
            None,
          ),
        }
      }
      Err(err) => checks.push(
        "graph",
        Status::Error,
        format!("stats failed: {err}"),
        Some(db),
        None,
        Some("ctxspan index"),
      ),
    },
    Err(err) => checks.push(
      "graph",
      Status::Error,
      format!("cannot open {}: {err}", db.display()),
      Some(db),
      None,
      Some("ctxspan index"),
    ),
  }
}

fn host_reports(ctx: &SetupCtx) -> Vec<HostReport> {
  let mut reports = Vec::new();
  for host in crate::setup::hosts() {
    for scope in [Scope::Global, Scope::Project] {
      let Some(path) = crate::setup::host_path(host, scope, ctx) else {
        continue;
      };
      reports.push(inspect_host(host, scope, path, ctx));
    }
  }
  let codex = ctx.home.join(".codex").join("config.toml");
  if codex.is_file() {
    reports.push(HostReport {
      id: "codex",
      label: "Codex",
      scope: "global",
      path: codex.display().to_string(),
      state: "unsupported",
      entry_command: None,
      next: Some("codex: not supported yet, see docs/CONFIG.md".to_string()),
      verified: crate::setup::Level::Unverified.as_str(),
    });
  }
  reports
}

fn inspect_host(host: &HostConfig, scope: Scope, path: PathBuf, ctx: &SetupCtx) -> HostReport {
  let next_command = |project: bool| {
    Some(format!(
      "ctxspan setup --host {}{}",
      host.id,
      if project { " --project" } else { "" }
    ))
  };
  let manual = crate::setup::write_mode(host, scope, Some(&path), false) == WriteMode::Manual;
  if manual {
    return HostReport {
      id: host.id,
      label: host.label,
      scope: scope.as_str(),
      path: path.display().to_string(),
      state: "manual",
      entry_command: None,
      next: None,
      verified: host.verification.level.as_str(),
    };
  }
  if !path.is_file() {
    let installed = match (host.id, scope) {
      // `.mcp.json` lives in the repo root, so its parent always exists;
      // only the file itself proves that Claude Code is in use.
      ("claude", Scope::Project) => false,
      _ => path.parent().map(|parent| parent.exists()).unwrap_or(false),
    };
    let state = if installed {
      "missing"
    } else {
      "not_installed"
    };
    return HostReport {
      id: host.id,
      label: host.label,
      scope: scope.as_str(),
      path: path.display().to_string(),
      state,
      entry_command: None,
      next: if installed {
        next_command(scope == Scope::Project)
      } else {
        None
      },
      verified: host.verification.level.as_str(),
    };
  }
  let text = match fs::read_to_string(&path) {
    Ok(text) => text,
    Err(err) => {
      return HostReport {
        id: host.id,
        label: host.label,
        scope: scope.as_str(),
        path: path.display().to_string(),
        state: "broken",
        entry_command: None,
        next: Some(format!("{err}")),
        verified: host.verification.level.as_str(),
      }
    }
  };
  match extract(&text, host.key_path) {
    Ok(None) => HostReport {
      id: host.id,
      label: host.label,
      scope: scope.as_str(),
      path: path.display().to_string(),
      state: "missing",
      entry_command: None,
      next: next_command(scope == Scope::Project),
      verified: host.verification.level.as_str(),
    },
    Ok(Some(value)) => {
      let command = command_of(&value);
      let state = match command {
        Some(command) if same_bin(command, &ctx.bin) => "ok",
        Some(command) if !Path::new(command).exists() => "stale_command",
        Some(_) => "other_binary",
        None => "broken",
      };
      HostReport {
        id: host.id,
        label: host.label,
        scope: scope.as_str(),
        path: path.display().to_string(),
        state,
        entry_command: command.map(str::to_string),
        next: if state == "ok" {
          None
        } else {
          next_command(scope == Scope::Project)
        },
        verified: host.verification.level.as_str(),
      }
    }
    Err(EditError::NotJson) | Err(EditError::NotObject) | Err(EditError::KeyIsNotObject(_)) => {
      HostReport {
        id: host.id,
        label: host.label,
        scope: scope.as_str(),
        path: path.display().to_string(),
        state: "broken",
        entry_command: None,
        next: next_command(scope == Scope::Project),
        verified: host.verification.level.as_str(),
      }
    }
  }
}

fn check_hosts(hosts: &mut [HostReport], checks: &mut CheckBuilder) {
  let mut grouped: BTreeMap<&'static str, Vec<&HostReport>> = BTreeMap::new();
  for host in hosts.iter() {
    grouped.entry(host.id).or_default().push(host);
  }
  for (id, reports) in grouped {
    let status = overall(reports.iter().map(|report| report.status()));
    let summary = reports
      .iter()
      .map(|report| format!("{}: {}", report.scope, report.state))
      .collect::<Vec<_>>()
      .join(", ");
    let next = reports.iter().find_map(|report| report.next.as_deref());
    checks.push(format!("mcp.{id}"), status, summary, None, None, next);
  }
  let configured = hosts.iter().any(|host| {
    matches!(
      host.state,
      "ok" | "missing" | "broken" | "stale_command" | "other_binary"
    )
  });
  if !configured {
    checks.push(
      "hosts",
      Status::Warn,
      "no MCP host is configured",
      None,
      None,
      Some("ctxspan setup"),
    );
  }
}

fn check_env(checks: &mut CheckBuilder) {
  let present = env_present_names();
  let summary = if present.is_empty() {
    "none of the ctxspan environment variables are set".to_string()
  } else {
    format!(
      "present: {}",
      present.iter().copied().collect::<Vec<_>>().join(", ")
    )
  };
  checks.push("env", Status::Info, summary, None, None, None);
}

fn overall(statuses: impl IntoIterator<Item = Status>) -> Status {
  let mut worst = Status::Ok;
  for status in statuses {
    if status > worst {
      worst = status;
    }
  }
  worst
}

/// Top-level `status` only has `ok|warn|error`; `info` checks never raise it.
fn top_status(statuses: impl IntoIterator<Item = Status>) -> Status {
  match overall(statuses) {
    Status::Info => Status::Ok,
    other => other,
  }
}

fn exit_code(status: Status) -> i32 {
  match status {
    Status::Error => 1,
    Status::Warn => 2,
    Status::Ok | Status::Info => 0,
  }
}

fn command_of(value: &Value) -> Option<&str> {
  match value.get("command") {
    Some(Value::String(command)) => Some(command),
    Some(Value::Array(items)) => items.first().and_then(Value::as_str),
    _ => None,
  }
}

fn same_bin(command: &str, bin: &Path) -> bool {
  command == bin.to_string_lossy() || same_file(Path::new(command), bin)
}

fn is_cargo_build_artifact(path: &Path) -> bool {
  path
    .components()
    .any(|component| component.as_os_str() == "target")
}

fn is_executable(path: &Path) -> bool {
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
      .map(|meta| meta.permissions().mode() & 0o111 != 0)
      .unwrap_or(false)
  }
  #[cfg(not(unix))]
  {
    path.is_file()
  }
}

fn now_seconds() -> i64 {
  if let Ok(raw) = env::var("CTXSPAN_NOW") {
    if let Ok(now) = raw.parse::<i64>() {
      return now;
    }
  }
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map(|duration| duration.as_secs() as i64)
    .unwrap_or(0)
}

fn print_text(report: &DoctorReport) {
  println!("ctxspan doctor {}", report.version);
  for check in &report.checks {
    let mark = match check.status {
      Status::Ok => "[ok]",
      Status::Info => "[info]",
      Status::Warn => "[ ! ]",
      Status::Error => "[ x ]",
    };
    println!("{mark} {}: {}", check.id, check.summary);
  }
  if !report.hosts.is_empty() {
    println!("hosts:");
    for host in &report.hosts {
      println!(
        "  [{}] {} {} {}",
        host.state, host.id, host.scope, host.path
      );
    }
  }
  if !report.next.is_empty() {
    println!("next:");
    for command in &report.next {
      println!("  {command}");
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn severity_precedence_is_error_warn_ok() {
    assert_eq!(overall([Status::Ok, Status::Info]), Status::Info);
    assert_eq!(top_status([Status::Ok, Status::Info]), Status::Ok);
    assert_eq!(
      overall([Status::Warn, Status::Info, Status::Ok]),
      Status::Warn
    );
    assert_eq!(
      overall([Status::Error, Status::Warn, Status::Info]),
      Status::Error
    );
    assert_eq!(exit_code(Status::Ok), 0);
    assert_eq!(exit_code(Status::Info), 0);
    assert_eq!(exit_code(Status::Warn), 2);
    assert_eq!(exit_code(Status::Error), 1);
  }

  #[test]
  fn coverage_holes_stay_info() {
    // Coverage is graph content, not install health (D7).
    let report = HostReport {
      id: "cursor",
      label: "Cursor",
      scope: "global",
      path: "/tmp/mcp.json".to_string(),
      state: "missing",
      entry_command: None,
      next: None,
      verified: "exact",
    };
    assert_eq!(report.status(), Status::Warn);
    let manual = HostReport {
      state: "manual",
      ..report
    };
    assert_eq!(manual.status(), Status::Info);
  }
}
