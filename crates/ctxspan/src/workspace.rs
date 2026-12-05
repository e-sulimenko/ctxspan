//! `ctxspan workspace`: a machine-managed yaml plus a derived link artifact.
//!
//! Only `link` (and `remove`, which relinks) writes `.ctxspan/workspace.json`;
//! `list` and `validate` are read-only and resolve live when needed.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use ctxspan_config::workspace::{
  parse_repo_spec, ExplicitLink, LinkKind, LinkSuppression, WorkspaceConfig, WorkspaceRepoConfig,
  DEFAULT_ARTIFACT, WORKSPACE_FILE,
};
use ctxspan_core::{repo_stamp, GraphStore, LinkStatus, MultiGraph, WorkspaceArtifact};

use crate::cli::WorkspaceCommand;

const VALIDATE_WARN_AGE_SECONDS: u64 = 3600;

pub fn run_workspace(
  cwd: &Path,
  workspace: Option<&Path>,
  command: &WorkspaceCommand,
) -> Result<()> {
  match command {
    WorkspaceCommand::Init { repos, force } => run_init(cwd, workspace, repos, *force),
    WorkspaceCommand::Link {
      json,
      no_write,
      kind,
    } => run_link(cwd, workspace, *json, *no_write, kind.as_deref()),
    WorkspaceCommand::List { json, kind } => run_list(cwd, workspace, *json, kind.as_deref()),
    WorkspaceCommand::Validate { json } => run_validate(cwd, workspace, *json),
    WorkspaceCommand::Remove {
      kind,
      id,
      from,
      to,
      dry_run,
    } => run_remove(
      cwd,
      workspace,
      kind,
      id,
      from.as_deref(),
      to.as_deref(),
      *dry_run,
    ),
  }
}

fn resolve_workspace_path(cwd: &Path, explicit: Option<&Path>) -> Result<PathBuf> {
  if let Some(path) = explicit {
    let path = if path.is_absolute() {
      path.to_path_buf()
    } else {
      cwd.join(path)
    };
    return Ok(if path.is_dir() {
      path.join(WORKSPACE_FILE)
    } else {
      path
    });
  }
  WorkspaceConfig::find(cwd).ok_or_else(|| {
    anyhow::anyhow!(
      "no {WORKSPACE_FILE} found (walked from {}); run `ctxspan workspace init --repo name=path`",
      cwd.display()
    )
  })
}

fn run_init(cwd: &Path, workspace: Option<&Path>, repos: &[String], force: bool) -> Result<()> {
  if repos.is_empty() {
    bail!("workspace init needs at least one --repo NAME=PATH (auto-discovery is not implemented)");
  }
  let path = match workspace {
    Some(path) => {
      let joined = if path.is_absolute() {
        path.to_path_buf()
      } else {
        cwd.join(path)
      };
      if joined.is_dir() {
        joined.join(WORKSPACE_FILE)
      } else {
        joined
      }
    }
    None => cwd.join(WORKSPACE_FILE),
  };
  if path.exists() && !force {
    bail!(
      "{} already exists; pass --force to overwrite",
      path.display()
    );
  }

  let mut entries = Vec::new();
  for spec in repos {
    let (name, root) = parse_repo_spec(spec)?;
    let absolute = if root.is_absolute() {
      root.clone()
    } else {
      cwd.join(&root)
    };
    if !absolute.is_dir() {
      bail!(
        "workspace repo `{name}` root does not exist: {}",
        absolute.display()
      );
    }
    // Keep the spec as typed (relative stays portable); load() canonicalizes.
    entries.push(WorkspaceRepoConfig {
      name,
      root,
      config: None,
      package: None,
    });
  }
  if let Some(parent) = path.parent() {
    std::fs::create_dir_all(parent)
      .with_context(|| format!("create directory {}", parent.display()))?;
  }
  WorkspaceConfig::minimal(entries).write(&path)?;
  println!("Created {}", path.display());
  println!("Next: ctxspan workspace link");
  Ok(())
}

fn open_graphs(config_path: &Path, cwd: &Path) -> Result<MultiGraph> {
  let (metas, config, resolved) = MultiGraph::open_workspace(cwd, config_path)?;
  let mut graphs = MultiGraph::open_metas(metas)?;
  graphs.attach_workspace(config, resolved)?;
  Ok(graphs)
}

fn load_config(config_path: &Path) -> Result<WorkspaceConfig> {
  WorkspaceConfig::load(config_path)
}

fn filter_links(
  artifact: &WorkspaceArtifact,
  kind: Option<&str>,
) -> Result<Vec<serde_json::Value>> {
  let kind = match kind {
    Some(value) => {
      Some(LinkKind::parse(value).ok_or_else(|| anyhow::anyhow!("unknown link kind `{value}`"))?)
    }
    None => None,
  };
  Ok(
    artifact
      .links
      .iter()
      .filter(|link| kind.is_none_or(|wanted| link.kind == wanted))
      .map(|link| serde_json::to_value(link))
      .collect::<Result<Vec<_>, _>>()?,
  )
}

fn print_artifact(artifact: &WorkspaceArtifact, kind: Option<&str>) -> Result<()> {
  let kind = match kind {
    Some(value) => {
      Some(LinkKind::parse(value).ok_or_else(|| anyhow::anyhow!("unknown link kind `{value}`"))?)
    }
    None => None,
  };
  println!(
    "WORKSPACE  {} repos · {} links ({} explicit, {} ignored, {} warning(s))",
    artifact.summary.repos,
    artifact.summary.links,
    artifact.summary.explicit,
    artifact.summary.ignored,
    artifact.summary.warnings,
  );
  for link in artifact
    .links
    .iter()
    .filter(|link| kind.is_none_or(|wanted| link.kind == wanted))
  {
    let roots: Vec<&str> = link
      .endpoints
      .iter()
      .map(|endpoint| endpoint.root.as_str())
      .collect();
    println!(
      "  {:<7} {:<38} {:.2}  {}  [{}]",
      link.kind.as_str(),
      link.id,
      link.confidence,
      link.evidence,
      roots.join(" ↔ ")
    );
  }
  for ignored in &artifact.ignored {
    if kind.is_none_or(|wanted| ignored.kind == wanted) {
      println!(
        "  ignored {:<7} {}  {}",
        ignored.kind.as_str(),
        ignored.id,
        ignored.reason
      );
    }
  }
  for warning in &artifact.warnings {
    println!(
      "  warning {} {}  {}",
      warning.kind, warning.id, warning.reason
    );
  }
  Ok(())
}

fn run_link(
  cwd: &Path,
  workspace: Option<&Path>,
  json: bool,
  no_write: bool,
  kind: Option<&str>,
) -> Result<()> {
  let path = resolve_workspace_path(cwd, workspace)?;
  let mut graphs = open_graphs(&path, cwd)?;
  let artifact = if no_write {
    graphs.workspace_link_preview()?
  } else {
    graphs.workspace_link()?
  };
  if json {
    let mut value = serde_json::to_value(&artifact)?;
    if let Some(object) = value.as_object_mut() {
      if let Some(wanted) = kind {
        let links = filter_links(&artifact, Some(wanted))?;
        object.insert("links".to_owned(), serde_json::Value::Array(links));
      }
    }
    println!("{}", serde_json::to_string_pretty(&value)?);
  } else {
    print_artifact(&artifact, kind)?;
    if no_write {
      println!("(not written: --no-write)");
    } else {
      println!(
        "Wrote {}",
        graphs
          .workspace()
          .map(|runtime| runtime.config.artifact.display().to_string())
          .unwrap_or_default()
      );
    }
  }
  if !artifact.warnings.is_empty() || artifact.summary.partial {
    eprintln!(
      "(exit 2: {} warning(s), partial={})",
      artifact.warnings.len(),
      artifact.summary.partial
    );
    std::process::exit(2);
  }
  Ok(())
}

fn run_list(cwd: &Path, workspace: Option<&Path>, json: bool, kind: Option<&str>) -> Result<()> {
  let path = resolve_workspace_path(cwd, workspace)?;
  let mut graphs = open_graphs(&path, cwd)?;
  let (artifact, status, reason, used_artifact) = graphs.workspace_artifact(true)?;
  let source = if used_artifact { "artifact" } else { "live" };
  if json {
    let mut value = serde_json::to_value(&artifact)?;
    if let Some(object) = value.as_object_mut() {
      object.insert("source".to_owned(), serde_json::json!(source));
      object.insert("status".to_owned(), serde_json::json!(status.as_str()));
      if let Some(wanted) = kind {
        let links = filter_links(&artifact, Some(wanted))?;
        object.insert("links".to_owned(), serde_json::Value::Array(links));
      }
    }
    if let Some(reason) = reason {
      if let Some(object) = value.as_object_mut() {
        object.insert("stale_reason".to_owned(), serde_json::json!(reason));
      }
    }
    println!("{}", serde_json::to_string_pretty(&value)?);
  } else {
    println!("source: {source}");
    println!("status: {}", status.as_str());
    if let Some(reason) = reason {
      println!("stale: {reason}");
    }
    print_artifact(&artifact, kind)?;
  }
  Ok(())
}

struct Check {
  name: String,
  status: &'static str,
  detail: String,
}

fn run_validate(cwd: &Path, workspace: Option<&Path>, json: bool) -> Result<()> {
  let path = match resolve_workspace_path(cwd, workspace) {
    Ok(path) => path,
    Err(err) => {
      if json {
        println!(
          "{}",
          serde_json::to_string_pretty(&serde_json::json!({
            "schema": "ctxspan.workspace.v1",
            "status": "error",
            "checks": [{ "name": "config", "status": "error", "detail": err.to_string() }],
            "next": ["Run `ctxspan workspace init --repo name=path`."],
          }))?
        );
      }
      eprintln!("{err}");
      std::process::exit(1);
    }
  };

  let mut checks: Vec<Check> = Vec::new();
  let mut next: Vec<String> = Vec::new();
  let config = match load_config(&path) {
    Ok(config) => {
      checks.push(Check {
        name: "config".to_owned(),
        status: "ok",
        detail: format!("{} repos", config.repos.len()),
      });
      config
    }
    Err(err) => {
      checks.push(Check {
        name: "config".to_owned(),
        status: "error",
        detail: err.to_string(),
      });
      return finish_validate(json, checks, next);
    }
  };

  let mut missing = false;
  let mut stale = false;
  for repo in &config.repos {
    let (config_file, graph_db) = repo_paths(repo)?;
    if !graph_db.is_file() {
      missing = true;
      checks.push(Check {
        name: format!("graph:{}", repo.name),
        status: "error",
        detail: format!(
          "graph database not found at {}; run `ctxspan index` in {}",
          graph_db.display(),
          repo.root.display()
        ),
      });
      next.push(format!("ctxspan index {}", repo.root.display()));
      continue;
    }
    match GraphStore::open(&graph_db) {
      Ok(store) => match repo_stamp(
        &repo.name,
        &repo.root,
        Some(&config_file),
        &graph_db,
        repo.package.as_deref(),
        &store,
      ) {
        Ok(stamp) => {
          let age = stamp.index_age_seconds.unwrap_or(0);
          if age > VALIDATE_WARN_AGE_SECONDS {
            stale = true;
            checks.push(Check {
              name: format!("index:{}", repo.name),
              status: "warn",
              detail: format!("index is {age}s old; run `ctxspan index`"),
            });
            next.push(format!("ctxspan index {}", repo.root.display()));
          } else {
            checks.push(Check {
              name: format!("index:{}", repo.name),
              status: "ok",
              detail: format!("{} nodes", stamp.nodes),
            });
          }
        }
        Err(err) => checks.push(Check {
          name: format!("index:{}", repo.name),
          status: "error",
          detail: err.to_string(),
        }),
      },
      Err(err) => {
        missing = true;
        checks.push(Check {
          name: format!("graph:{}", repo.name),
          status: "error",
          detail: err.to_string(),
        });
      }
    }
  }

  if !missing {
    match open_graphs(&path, cwd) {
      Ok(mut graphs) => match graphs.workspace_artifact(true) {
        Ok((artifact, status, reason, _used_artifact)) => {
          let link_status = if status == LinkStatus::Fresh {
            "ok"
          } else {
            "warn"
          };
          checks.push(Check {
            name: "links".to_owned(),
            status: link_status,
            detail: match &reason {
              Some(reason) => format!("{} links ({reason})", artifact.links.len()),
              None => format!("{} links", artifact.links.len()),
            },
          });
          if status != LinkStatus::Fresh {
            stale = true;
            next.push("ctxspan workspace link".to_owned());
          }
          if !artifact.warnings.is_empty() {
            stale = true;
            for warning in &artifact.warnings {
              checks.push(Check {
                name: format!("link:{}", warning.kind),
                status: "warn",
                detail: format!("{}: {}", warning.id, warning.reason),
              });
            }
          }
        }
        Err(err) => {
          checks.push(Check {
            name: "links".to_owned(),
            status: "error",
            detail: err.to_string(),
          });
        }
      },
      Err(err) => checks.push(Check {
        name: "links".to_owned(),
        status: "error",
        detail: err.to_string(),
      }),
    }
  }

  let has_error = checks.iter().any(|check| check.status == "error");
  if has_error {
    next.push("Fix the errors above, then rerun `ctxspan workspace validate`.".to_owned());
  } else if stale {
    next.push("Run `ctxspan index` and `ctxspan workspace link`.".to_owned());
  }
  let _ = (missing, stale);
  finish_validate(json, checks, next)
}

fn finish_validate(json: bool, checks: Vec<Check>, next: Vec<String>) -> Result<()> {
  let status = if checks.iter().any(|check| check.status == "error") {
    "error"
  } else if checks.iter().any(|check| check.status == "warn") {
    "warn"
  } else {
    "ok"
  };
  if json {
    let checks: Vec<serde_json::Value> = checks
      .iter()
      .map(|check| {
        serde_json::json!({
          "name": check.name,
          "status": check.status,
          "detail": check.detail,
        })
      })
      .collect();
    println!(
      "{}",
      serde_json::to_string_pretty(&serde_json::json!({
        "schema": "ctxspan.workspace.v1",
        "status": status,
        "checks": checks,
        "next": next,
      }))?
    );
  } else {
    println!("WORKSPACE VALIDATE  {status}");
    for check in &checks {
      println!("  {:<5} {:<24} {}", check.status, check.name, check.detail);
    }
    for step in &next {
      println!("  next: {step}");
    }
  }
  use std::io::Write as _;
  let _ = std::io::stdout().flush();
  match status {
    "error" => std::process::exit(1),
    "warn" => std::process::exit(2),
    _ => Ok(()),
  }
}

fn repo_paths(repo: &WorkspaceRepoConfig) -> Result<(PathBuf, PathBuf)> {
  let (config_file, graph_db) = match &repo.config {
    Some(path) => (path.clone(), ctxspan_config::graph_db_path(path)),
    None => {
      let candidate = ctxspan_config::default_config_path(&repo.root);
      if candidate.is_file() {
        (candidate.clone(), ctxspan_config::graph_db_path(&candidate))
      } else {
        let home = ctxspan_config::home_config_path();
        (home, ctxspan_config::repo_graph_db(&repo.root))
      }
    }
  };
  Ok((config_file, graph_db))
}

fn normalize_http_id_path(path: &str) -> String {
  let mut path = path.trim().replace('\\', "/");
  while path.contains("//") {
    path = path.replace("//", "/");
  }
  if path.len() > 1 && path.ends_with('/') {
    path.pop();
  }
  if path.starts_with('/') {
    path
  } else {
    format!("/{path}")
  }
}

fn canonical_http_id(value: &str) -> Option<String> {
  let rest = value
    .strip_prefix("route:")
    .or_else(|| value.strip_prefix("http_call:"))
    .or_else(|| value.strip_prefix("http:"))?;
  let (method, path) = rest.split_once(' ')?;
  Some(format!(
    "http:{} {}",
    method.trim().to_uppercase(),
    normalize_http_id_path(path)
  ))
}

/// The `CrossLink.id` an explicit config link resolves to, so `remove --id`
/// can match route:/http_call: spellings as well as the canonical `http:` form.
fn explicit_link_id(link: &ExplicitLink) -> String {
  match link.kind {
    LinkKind::Http => canonical_http_id(&link.from)
      .or_else(|| canonical_http_id(&link.to))
      .unwrap_or_else(|| link.from.clone()),
    LinkKind::Rabbit | LinkKind::Route => format!("{} -> {}", link.from, link.to),
    _ => link.from.clone(),
  }
}

fn run_remove(
  cwd: &Path,
  workspace: Option<&Path>,
  kind: &str,
  id: &str,
  from: Option<&str>,
  to: Option<&str>,
  dry_run: bool,
) -> Result<()> {
  let path = resolve_workspace_path(cwd, workspace)?;
  let kind = LinkKind::parse(kind).ok_or_else(|| anyhow::anyhow!("unknown link kind `{kind}`"))?;
  // Accept `route:`/`http_call:`/`http:` spellings for HTTP links; the link id
  // itself is canonical `http:METHOD path`.
  let id = if kind == LinkKind::Http {
    canonical_http_id(id).unwrap_or_else(|| id.to_owned())
  } else {
    id.to_owned()
  };
  let mut config = load_config(&path)?;

  let matches = |link: &ExplicitLink| {
    link.kind == kind
      && explicit_link_id(link) == id
      && from.is_none_or(|name| {
        config
          .repo(name)
          .is_some_and(|repo| repo.root.display().to_string() == link.from_root)
      })
      && to.is_none_or(|name| {
        config
          .repo(name)
          .is_some_and(|repo| repo.root.display().to_string() == link.to_root)
      })
  };

  let explicit = config.links.iter().position(matches);
  let mut removed_explicit = false;
  let action;
  if let Some(index) = explicit {
    let link = config.links.remove(index);
    removed_explicit = true;
    action = format!("removed explicit link {} -> {}", link.from, link.to);
  } else {
    let already = config.suppress.iter().any(|suppression| {
      suppression.kind == kind
        && suppression.id == id
        && suppression.from_root == from.map(str::to_owned)
        && suppression.to_root == to.map(str::to_owned)
    });
    if !already {
      config.suppress.push(LinkSuppression {
        kind,
        id: id.clone(),
        from_root: from.map(str::to_owned),
        to_root: to.map(str::to_owned),
      });
    }
    action = format!("suppressed auto link {id}");
  }

  println!("{action}");
  if dry_run {
    println!("(dry run: workspace yaml and artifact not written)");
    return Ok(());
  }
  config.write(&path)?;
  let mut graphs = open_graphs(&path, cwd)?;
  let artifact = graphs.workspace_link()?;
  if !removed_explicit {
    let still_linked = artifact
      .links
      .iter()
      .any(|link| link.kind == kind && link.id == id);
    if still_linked {
      println!("warning: {id} is still linked (explicit link or a different id)");
    } else {
      println!("suppressed {id}: no longer linked");
    }
  }
  println!(
    "Reparsed {} links; wrote {}",
    artifact.links.len(),
    path
      .parent()
      .map(|parent| parent.join(DEFAULT_ARTIFACT))
      .unwrap_or_else(|| PathBuf::from(DEFAULT_ARTIFACT))
      .display()
  );
  Ok(())
}
