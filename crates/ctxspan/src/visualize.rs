use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use anyhow::{bail, Context, Result};
use ctxspan_core::{
  GraphMeta, ImpactQuery, MultiGraph, PathDirection, DEFAULT_BLAST_RADIUS_DEPTH,
  DEFAULT_IMPACT_DEPTH, DEFAULT_LIMIT, DEFAULT_NEIGHBORS_DEPTH, DEFAULT_PATH_HOPS,
  DEFAULT_ROUTE_TO_DATA_DEPTH, MAX_IMPACT_LIMIT, MAX_NEIGHBORS_DEPTH, MAX_PATH_HOPS,
};
use serde_json::{json, Value};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::impact::{collect_change_set, ChangeArgs};

const HTML: &str = include_str!("../assets/visualize.html");
const CSS: &str = include_str!("../assets/visualize.css");
const JS: &str = include_str!("../assets/cytoscape.min.js");

/// Must match the placeholder inside `assets/visualize.html` byte for byte.
const DEFAULT_INIT_JSON: &str =
  r#"{"schema":"ctxspan.visualize.v1","impact":null,"path":null,"callers":null}"#;

const CALLERS_OVERLAY_NOTE: &str =
  "Только статические входящие CALLS; пустой список не доказывает отсутствие вызовов.";

/// `GET /api/impact` accepts a bounded number of paths per request.
const MAX_IMPACT_FILES: usize = 500;

/// Discovery-only ceiling for `/api/kinds`: the `Путь`/`Граница` lists need
/// every operation id (a repository with 404 `gql` fields, ADR-035), while the
/// impact/walk endpoints keep the tighter `MAX_IMPACT_LIMIT`.
const MAX_DISCOVERY_LIMIT: usize = 2000;

/// `--direction` on the CLI. Core owns the traversal enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum PathDirectionArg {
  Out,
  In,
  Both,
}

impl From<PathDirectionArg> for PathDirection {
  fn from(arg: PathDirectionArg) -> Self {
    match arg {
      PathDirectionArg::Out => PathDirection::Out,
      PathDirectionArg::In => PathDirection::In,
      PathDirectionArg::Both => PathDirection::Both,
    }
  }
}

/// Owned flags of `ctxspan visualize`; borrowing them would leak lifetimes
/// through the whole server loop.
pub struct VisualizeOptions {
  pub no_open: bool,
  pub workspace: Option<PathBuf>,
  pub saved_impact: Option<PathBuf>,
  pub files: Vec<String>,
  pub since: Option<String>,
  pub staged: bool,
  pub working_tree: bool,
  pub stdin: bool,
  pub impact_depth: usize,
  pub impact_limit: usize,
  pub include_tests: bool,
  pub from: Option<String>,
  pub to: Option<String>,
  pub kinds: Vec<String>,
  pub direction: PathDirectionArg,
  pub path_hops: usize,
  pub callers: Option<String>,
  pub callers_depth: usize,
}

struct VisualizeState {
  html: String,
  /// Same directory the embedded impact used, so `/api/impact` refresh resolves
  /// `query.files` identically to the CLI startup path.
  base_dir: Option<String>,
}

pub fn run_visualize(meta: &GraphMeta, cwd: &Path, options: VisualizeOptions) -> Result<()> {
  if options.workspace.is_none() && !meta.graph_db.is_file() {
    bail!(
      "graph database not found at {}; run `ctxspan index` first",
      meta.graph_db.display()
    );
  }

  let mut graphs = if let Some(path) = &options.workspace {
    let (metas, config, config_path) = MultiGraph::open_workspace(cwd, path)?;
    let mut graphs = MultiGraph::open_metas(metas)?;
    graphs.attach_workspace(config, config_path)?;
    graphs
  } else {
    MultiGraph::open_metas(vec![meta.clone()])?
  };
  let initial = initial_state(&mut graphs, cwd, &options)?;
  let html = render_html(&initial)?;
  let state = VisualizeState {
    html,
    base_dir: Some(cwd.display().to_string()),
  };

  let server =
    Server::http("127.0.0.1:0").map_err(|err| anyhow::anyhow!("listen on 127.0.0.1: {err}"))?;
  let port = match server.server_addr().to_ip() {
    Some(addr) => addr.port(),
    None => bail!("visualize listened on a non-TCP address"),
  };
  let url = format!("http://127.0.0.1:{port}/");
  println!("{url}");
  io::stdout().flush()?;
  if !options.no_open {
    open_browser(&url);
  }

  for request in server.incoming_requests() {
    handle(&mut graphs, &state, request);
  }
  Ok(())
}

/// Impact, path, and callers baked into the served page. Errors here happen
/// before the URL is printed, so a bad ref or JSON is visible immediately.
fn initial_state(graphs: &mut MultiGraph, cwd: &Path, options: &VisualizeOptions) -> Result<Value> {
  // Additive echo of the change-set providers for the P1 context block. The
  // impact payload itself is unchanged; `since` keeps the git ref visible.
  let mut source = Value::Null;
  let impact = if let Some(path) = &options.saved_impact {
    Some(load_saved_impact(path)?)
  } else if has_change_flags(options) {
    let (files, sources) = collect_change_set(
      &ChangeArgs {
        files: &options.files,
        since: options.since.as_deref(),
        staged: options.staged,
        working_tree: options.working_tree,
        stdin: options.stdin,
      },
      cwd,
    )?;
    source = json!({
      "sources": sources.clone(),
      "ref": options.since,
      "staged": options.staged,
      "working_tree": options.working_tree,
    });
    let query = ImpactQuery {
      files,
      depth: options.impact_depth,
      limit: options.impact_limit,
      include_tests: options.include_tests,
      base_dir: Some(cwd.display().to_string()),
      sources,
    };
    let response = graphs.impact(&query, None)?;
    Some(serde_json::to_value(&response)?)
  } else {
    None
  };

  let path = match (&options.from, &options.to) {
    (Some(from), Some(to)) => {
      let response = graphs.shortest_path(
        from,
        to,
        Some(options.kinds.clone()),
        options.direction.into(),
        options.path_hops,
        None,
      )?;
      Some(serde_json::to_value(&response)?)
    }
    _ => None,
  };

  let callers = match &options.callers {
    Some(name) => {
      let data = callers_overlay(graphs, name, options.callers_depth, DEFAULT_LIMIT, None)?;
      Some(json!({
        "id": data
          .get("resolved_id")
          .and_then(Value::as_str)
          .unwrap_or(name.as_str()),
        "depth": options.callers_depth,
        "data": data,
      }))
    }
    None => None,
  };

  let combined = impact.is_some() && path.is_some();
  Ok(json!({
    "schema": "ctxspan.visualize.v1",
    "combined": combined,
    "impact": impact,
    "path": path,
    "callers": callers,
    "source": source,
  }))
}

fn has_change_flags(options: &VisualizeOptions) -> bool {
  !options.files.is_empty()
    || options.since.is_some()
    || options.staged
    || options.working_tree
    || options.stdin
}

fn load_saved_impact(path: &Path) -> Result<Value> {
  let text = if path.as_os_str() == "-" {
    let mut text = String::new();
    io::stdin()
      .read_to_string(&mut text)
      .context("--impact: read JSON from stdin")?;
    text
  } else {
    fs::read_to_string(path).with_context(|| format!("--impact: read {}", path.display()))?
  };
  let value: Value = serde_json::from_str(&text)
    .map_err(|err| anyhow::anyhow!("--impact: not valid JSON: {err}"))?;
  let ok = value.as_object().is_some_and(|object| {
    object
      .get("schema")
      .and_then(Value::as_str)
      .is_some_and(|schema| schema.starts_with("ctxspan.impact."))
      && object.get("changed").is_some_and(Value::is_array)
      && object.get("affected").is_some_and(Value::is_array)
  });
  if !ok {
    bail!(
      "--impact: expected `ctxspan impact --format json` output (schema ctxspan.impact.*, arrays `changed` and `affected`)"
    );
  }
  Ok(value)
}

fn render_html(initial: &Value) -> Result<String> {
  let json = serde_json::to_string(initial)?;
  let escaped = escape_json_for_script(&json);
  Ok(HTML.replacen(DEFAULT_INIT_JSON, &escaped, 1))
}

/// A `</script>` or `<!--` inside an id must not close the init block.
fn escape_json_for_script(json: &str) -> String {
  json
    .replace('&', "\\u0026")
    .replace('<', "\\u003c")
    .replace('>', "\\u003e")
    .replace('\u{2028}', "\\u2028")
    .replace('\u{2029}', "\\u2029")
}

fn open_browser(url: &str) {
  let url = url.to_owned();
  let started = thread::Builder::new()
    .name("visualize-open".to_owned())
    .spawn(
      move || match spawn_opener(&url).and_then(|mut child| child.wait()) {
        Ok(status) if status.success() => {}
        Ok(status) => {
          eprintln!("failed to open browser: {status}; the page is still at the URL above")
        }
        Err(err) => eprintln!("failed to open browser: {err}; the page is still at the URL above"),
      },
    );
  if let Err(err) = started {
    eprintln!("failed to open browser: {err}");
  }
}

#[cfg(target_os = "macos")]
fn spawn_opener(url: &str) -> io::Result<std::process::Child> {
  let mut cmd = Command::new("open");
  cmd.arg(url);
  spawn_quiet(cmd)
}

#[cfg(target_os = "windows")]
fn spawn_opener(url: &str) -> io::Result<std::process::Child> {
  let mut cmd = Command::new("cmd");
  cmd.args(["/C", "start", "", url]);
  spawn_quiet(cmd)
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn spawn_opener(url: &str) -> io::Result<std::process::Child> {
  if is_wsl() {
    let mut wslview = Command::new("wslview");
    wslview.arg(url);
    if let Ok(child) = spawn_quiet(wslview) {
      return Ok(child);
    }
    let mut cmd = Command::new("cmd.exe");
    cmd.args(["/C", "start", "", url]);
    if let Ok(child) = spawn_quiet(cmd) {
      return Ok(child);
    }
  }
  let mut xdg = Command::new("xdg-open");
  xdg.arg(url);
  spawn_quiet(xdg)
}

fn spawn_quiet(mut cmd: Command) -> io::Result<std::process::Child> {
  cmd
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn()
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn is_wsl() -> bool {
  if std::env::var_os("WSL_DISTRO_NAME").is_some() || std::env::var_os("WSL_INTEROP").is_some() {
    return true;
  }
  std::fs::read_to_string("/proc/sys/kernel/osrelease")
    .map(|text| looks_like_wsl(&text))
    .unwrap_or(false)
}

#[cfg(any(test, not(any(target_os = "macos", target_os = "windows"))))]
fn looks_like_wsl(osrelease: &str) -> bool {
  let text = osrelease.to_ascii_lowercase();
  text.contains("microsoft") || text.contains("wsl")
}

fn handle(graphs: &mut MultiGraph, state: &VisualizeState, mut request: Request) {
  let _ = io::copy(request.as_reader(), &mut io::sink());
  if request.method() != &Method::Get {
    respond_empty(request, 404);
    return;
  }
  let url = request.url().to_owned();
  let (path, query) = split_path_query(&url);
  match path {
    "/" => respond_text(request, 200, "text/html; charset=utf-8", &state.html),
    "/visualize.css" => respond_text(request, 200, "text/css; charset=utf-8", CSS),
    "/cytoscape.min.js" => respond_text(request, 200, "text/javascript; charset=utf-8", JS),
    "/api/meta" => handle_meta(graphs, request),
    "/api/find" => handle_find(graphs, request, query),
    "/api/kinds" => handle_kinds(graphs, request, query),
    "/api/explain" => handle_explain(graphs, request, query),
    "/api/neighbors" => handle_neighbors(graphs, request, query),
    "/api/cycles" => handle_cycles(graphs, request, query),
    "/api/hubs" => handle_hubs(graphs, request, query),
    "/api/route" => handle_route(graphs, request, query),
    "/api/coverage" => handle_coverage(graphs, request, query),
    "/api/boundaries" => handle_boundaries(graphs, request, query),
    "/api/modules" => handle_modules(graphs, request, query),
    "/api/blast" => handle_blast(graphs, request, query),
    "/api/callers" => handle_callers(graphs, request, query),
    "/api/callers-tree" => handle_callers_tree(graphs, request, query),
    "/api/module-path" => handle_module_path(graphs, request, query),
    "/api/impact" => handle_impact(graphs, state, request, query),
    "/api/path" => handle_path(graphs, request, query),
    "/api/open" => handle_open(graphs, request, query),
    _ => respond_empty(request, 404),
  }
}

/// Stats plus the repository root. `root` is additive; the stats contract is unchanged.
/// P2 adds git identity, an explicit `stale`/`stale_reason`, and (in workspace
/// mode) a `workspace` object with per-repo counts, ages and cross-repo links.
fn handle_meta(graphs: &mut MultiGraph, request: Request) {
  let root = if graphs.workspace().is_some() {
    None
  } else {
    graphs
      .repo_root()
      .map(|path| path.display().to_string())
      .filter(|path| !path.is_empty())
  };
  let stats = match graphs.stats(None) {
    Ok(stats) => stats,
    Err(err) => {
      respond_json(request, Err(err));
      return;
    }
  };
  let mark = match graphs.freshness(None) {
    Ok(mark) => mark,
    Err(err) => {
      respond_json(request, Err(err));
      return;
    }
  };
  let mut value = match serde_json::to_value(&stats) {
    Ok(value) => value,
    Err(err) => {
      respond_json(request, Err(err.into()));
      return;
    }
  };
  if let Some(object) = value.as_object_mut() {
    object.insert(
      "root".to_owned(),
      root.clone().map(Value::String).unwrap_or(Value::Null),
    );
    object.insert("stale".to_owned(), json!(mark.stale));
    object.insert(
      "stale_reason".to_owned(),
      mark
        .reason
        .clone()
        .map(Value::String)
        .unwrap_or(Value::Null),
    );
    object.insert(
      "index_age_seconds".to_owned(),
      mark
        .index_age_seconds
        .map(|age| json!(age))
        .unwrap_or(Value::Null),
    );
    if let Some(root) = root.as_deref() {
      insert_git_identity(object, Path::new(root));
    } else {
      insert_git_identity(object, Path::new(""));
    }
  }
  if let Some(list) = value.get_mut("graphs").and_then(Value::as_array_mut) {
    for graph in list {
      if let Some(object) = graph.as_object_mut() {
        let root = object
          .get("root")
          .and_then(Value::as_str)
          .unwrap_or("")
          .to_owned();
        insert_git_identity(object, Path::new(&root));
      }
    }
  }
  if graphs.workspace().is_some() {
    let workspace = workspace_meta(graphs, &value);
    if let Some(object) = value.as_object_mut() {
      object.insert("workspace".to_owned(), workspace);
    }
  }
  let body = graphs.answer_json(None, &value);
  respond_json(request, body);
}

#[derive(Debug, Default)]
struct GitInfo {
  git: bool,
  branch: Option<String>,
  head: Option<String>,
}

fn insert_git_identity(object: &mut serde_json::Map<String, Value>, root: &Path) {
  let info = git_info(root);
  object.insert("git".to_owned(), json!(info.git));
  object.insert(
    "branch".to_owned(),
    info.branch.map(Value::String).unwrap_or(Value::Null),
  );
  object.insert(
    "head".to_owned(),
    info.head.map(Value::String).unwrap_or(Value::Null),
  );
}

/// Read the branch and short HEAD without a new dependency: `git rev-parse`
/// when git is available, then a `.git/HEAD` fallback for stripped images.
fn git_info(root: &Path) -> GitInfo {
  if root.as_os_str().is_empty() {
    return GitInfo::default();
  }
  let branch = run_git(root, &["rev-parse", "--abbrev-ref", "HEAD"]);
  let head = run_git(root, &["rev-parse", "--short", "HEAD"]);
  if branch.is_some() || head.is_some() {
    return GitInfo {
      git: true,
      branch,
      head,
    };
  }
  let dot_git = root.join(".git");
  let head_path = if dot_git.is_dir() {
    Some(dot_git.join("HEAD"))
  } else if dot_git.is_file() {
    fs::read_to_string(&dot_git)
      .ok()
      .and_then(|text| {
        text
          .trim()
          .strip_prefix("gitdir:")
          .map(str::trim)
          .map(str::to_owned)
      })
      .map(|path| {
        let path = Path::new(&path);
        if path.is_absolute() {
          path.join("HEAD")
        } else {
          root.join(path).join("HEAD")
        }
      })
  } else {
    None
  };
  let Some(head_text) = head_path.and_then(|path| fs::read_to_string(path).ok()) else {
    return GitInfo::default();
  };
  let head_text = head_text.trim();
  if let Some(reference) = head_text.strip_prefix("ref: ") {
    let branch = reference.strip_prefix("refs/heads/").unwrap_or(reference);
    let sha = read_git_ref(root, reference);
    GitInfo {
      git: true,
      branch: Some(branch.to_owned()),
      head: sha.as_deref().map(short_sha),
    }
  } else {
    GitInfo {
      git: true,
      branch: None,
      head: Some(short_sha(head_text)),
    }
  }
}

fn run_git(root: &Path, args: &[&str]) -> Option<String> {
  let output = Command::new("git")
    .arg("-C")
    .arg(root)
    .args(args)
    .output()
    .ok()?;
  if !output.status.success() {
    return None;
  }
  let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
  (!text.is_empty()).then_some(text)
}

fn read_git_ref(root: &Path, reference: &str) -> Option<String> {
  let loose = root.join(".git").join(reference);
  if let Ok(text) = fs::read_to_string(loose) {
    let text = text.trim();
    if !text.is_empty() {
      return Some(text.to_owned());
    }
  }
  let packed = fs::read_to_string(root.join(".git").join("packed-refs")).ok()?;
  for line in packed.lines() {
    let line = line.trim();
    if line.starts_with('#') || line.starts_with('^') {
      continue;
    }
    let mut parts = line.split_whitespace();
    if let (Some(sha), Some(name)) = (parts.next(), parts.next()) {
      if name == reference {
        return Some(sha.to_owned());
      }
    }
  }
  None
}

fn short_sha(sha: &str) -> String {
  sha.chars().take(7).collect()
}

fn workspace_meta(graphs: &mut MultiGraph, meta: &Value) -> Value {
  let stats_by_root: std::collections::HashMap<String, &Value> = meta
    .get("graphs")
    .and_then(Value::as_array)
    .map(|list| {
      list
        .iter()
        .filter_map(|graph| {
          graph
            .get("root")
            .and_then(Value::as_str)
            .map(|root| (root.to_owned(), graph))
        })
        .collect()
    })
    .unwrap_or_default();
  let (status, reason, from_disk, links, links_total, config) =
    match graphs.workspace_artifact(false) {
      Ok((artifact, status, reason, from_disk)) => {
        let links_total = artifact.links.len();
        let links: Vec<Value> = artifact
          .links
          .iter()
          .take(500)
          .filter_map(|link| serde_json::to_value(link).ok())
          .collect();
        (
          status.as_str().to_owned(),
          reason,
          from_disk,
          links,
          links_total,
          artifact.config,
        )
      }
      Err(err) => (
        "invalid".to_owned(),
        Some(err.to_string()),
        false,
        Vec::new(),
        0,
        String::new(),
      ),
    };
  let mut repos = Vec::new();
  if let Ok(stamps) = graphs.workspace_repos() {
    for stamp in stamps {
      let graph = stats_by_root.get(&stamp.root);
      let mut object = serde_json::Map::new();
      object.insert("name".to_owned(), json!(stamp.name));
      object.insert("root".to_owned(), json!(stamp.root));
      object.insert(
        "package".to_owned(),
        stamp.package.map(Value::String).unwrap_or(Value::Null),
      );
      object.insert("nodes".to_owned(), json!(stamp.nodes));
      object.insert(
        "edges".to_owned(),
        graph
          .and_then(|graph| graph.get("total_edges"))
          .cloned()
          .unwrap_or(json!(0)),
      );
      object.insert(
        "indexed_at".to_owned(),
        stamp.indexed_at.map(|ts| json!(ts)).unwrap_or(Value::Null),
      );
      object.insert(
        "index_age_seconds".to_owned(),
        stamp
          .index_age_seconds
          .map(|age| json!(age))
          .unwrap_or(Value::Null),
      );
      object.insert(
        "commit".to_owned(),
        stamp.commit.map(Value::String).unwrap_or(Value::Null),
      );
      insert_git_identity(&mut object, Path::new(&stamp.root));
      repos.push(Value::Object(object));
    }
  }
  let runtime_reason = graphs
    .workspace()
    .and_then(|runtime| runtime.reason.clone());
  json!({
    "config": config,
    "status": status,
    "reason": reason.or(runtime_reason),
    "from_disk": from_disk,
    "repos": repos,
    "links": links,
    "links_total": links_total,
  })
}

fn handle_find(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(q) = query_param(query, "q") else {
    respond_empty(request, 400);
    return;
  };
  let root = root_param(query);
  let found = graphs.find(&q, DEFAULT_LIMIT, root.as_deref());
  let body = found.and_then(|found| graphs.answer_json(root.as_deref(), &found));
  respond_json(request, body);
}

/// Additive: the ids behind the discovery lists. Only the kinds the page
/// offers for `Граница` and `Путь` are accepted, so this is not a graph dump.
const DISCOVERY_KINDS: &[&str] = &["pkg", "crate", "mod", "route", "gql"];

fn handle_kinds(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(raw) = query_param(query, "kinds") else {
    respond_empty(request, 400);
    return;
  };
  let kinds: Vec<String> = raw
    .split(',')
    .map(str::trim)
    .filter(|kind| DISCOVERY_KINDS.contains(kind))
    .map(str::to_owned)
    .collect();
  if kinds.is_empty() {
    respond_empty(request, 400);
    return;
  }
  let Some(limit) = query_usize(query, "limit") else {
    respond_empty(request, 400);
    return;
  };
  let limit = limit.unwrap_or(DEFAULT_LIMIT);
  if !(1..=MAX_DISCOVERY_LIMIT).contains(&limit) {
    respond_empty(request, 400);
    return;
  }
  let nodes = graphs.nodes_of_kinds(&kinds, limit, root_param(query).as_deref());
  let body = nodes.and_then(|nodes| graphs.answer_json(None, &json!({ "nodes": nodes })));
  respond_json(request, body);
}

/// Additive: one node with per-edge `why`, extractor docs and blind spots.
/// The core `explain` contract is unchanged; `limit` bounds each direction.
fn handle_explain(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(id) = query_param(query, "id") else {
    respond_empty(request, 400);
    return;
  };
  if id.trim().is_empty() {
    respond_empty(request, 400);
    return;
  }
  let Some(limit) = query_usize(query, "limit") else {
    respond_empty(request, 400);
    return;
  };
  let limit = limit.unwrap_or(DEFAULT_LIMIT);
  if !(1..=MAX_IMPACT_LIMIT).contains(&limit) {
    respond_empty(request, 400);
    return;
  }
  let explain = graphs.explain(&id, limit, root_param(query).as_deref());
  let body = explain.and_then(|explain| graphs.answer_json(None, &explain));
  respond_json(request, body);
}

fn handle_neighbors(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(id) = query_param(query, "id") else {
    respond_empty(request, 400);
    return;
  };
  let depth = match query_param(query, "depth") {
    None => DEFAULT_NEIGHBORS_DEPTH,
    Some(raw) if raw.is_empty() => DEFAULT_NEIGHBORS_DEPTH,
    Some(raw) => match raw.parse::<usize>() {
      Ok(depth) => depth,
      Err(_) => {
        respond_empty(request, 400);
        return;
      }
    },
  };
  if depth > MAX_NEIGHBORS_DEPTH {
    respond_empty(request, 400);
    return;
  }
  let Some(limit) = query_usize(query, "limit") else {
    respond_empty(request, 400);
    return;
  };
  let limit = limit.unwrap_or(DEFAULT_LIMIT);
  if !(1..=MAX_IMPACT_LIMIT).contains(&limit) {
    respond_empty(request, 400);
    return;
  }
  let root = root_param(query);
  let kinds = match query_param(query, "kinds") {
    None => None,
    Some(raw) => {
      let kinds: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|kind| !kind.is_empty())
        .map(str::to_owned)
        .collect();
      if kinds.is_empty() {
        None
      } else {
        Some(kinds)
      }
    }
  };
  let neighbors = graphs.neighbors(&id, depth, kinds, limit, root.as_deref());
  let body = neighbors.and_then(|neighbors| graphs.answer_json(root.as_deref(), &neighbors));
  respond_json(request, body);
}

fn handle_cycles(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(kind) = query_param(query, "kind") else {
    respond_empty(request, 400);
    return;
  };
  let Some(limit) = query_usize(query, "limit") else {
    respond_empty(request, 400);
    return;
  };
  let limit = limit.unwrap_or(DEFAULT_LIMIT);
  if !(1..=MAX_IMPACT_LIMIT).contains(&limit) {
    respond_empty(request, 400);
    return;
  }
  let root = root_param(query);
  let cycles = graphs.cycles(&kind, limit, root.as_deref());
  let body = cycles.and_then(|cycles| graphs.answer_json(root.as_deref(), &cycles));
  respond_json(request, body);
}

fn handle_hubs(graphs: &mut MultiGraph, request: Request, query: &str) {
  let root = root_param(query);
  let hubs = graphs.hubs(root.as_deref());
  let body = hubs.and_then(|hubs| graphs.answer_json(root.as_deref(), &hubs));
  respond_json(request, body);
}

fn handle_route(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(id) = query_param(query, "id") else {
    respond_empty(request, 400);
    return;
  };
  let root = root_param(query);
  let route = graphs.route_to_data(
    &id,
    DEFAULT_ROUTE_TO_DATA_DEPTH,
    None,
    DEFAULT_LIMIT,
    root.as_deref(),
  );
  let body = route.and_then(|route| graphs.answer_json(root.as_deref(), &route));
  respond_json(request, body);
}

fn handle_coverage(graphs: &mut MultiGraph, request: Request, query: &str) {
  let include_tests = query_bool(query, "include_tests").unwrap_or(false);
  let Some(limit) = query_usize(query, "limit") else {
    respond_empty(request, 400);
    return;
  };
  let limit = limit.unwrap_or(DEFAULT_LIMIT);
  if !(1..=MAX_IMPACT_LIMIT).contains(&limit) {
    respond_empty(request, 400);
    return;
  }
  let root = root_param(query);
  let response = graphs.coverage_with_test_policy(limit, root.as_deref(), include_tests);
  let body = response.and_then(|coverage| graphs.answer_json(root.as_deref(), &coverage));
  respond_json(request, body);
}

fn handle_modules(graphs: &mut MultiGraph, request: Request, query: &str) {
  let root = root_param(query);
  let modules = graphs.modules(DEFAULT_LIMIT, root.as_deref());
  let body = modules.and_then(|modules| graphs.answer_json(root.as_deref(), &modules));
  respond_json(request, body);
}

fn handle_blast(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(id) = query_param(query, "id") else {
    respond_empty(request, 400);
    return;
  };
  let Some(depth) = query_usize(query, "depth") else {
    respond_empty(request, 400);
    return;
  };
  let depth = depth.unwrap_or(DEFAULT_BLAST_RADIUS_DEPTH);
  let Some(limit) = query_usize(query, "limit") else {
    respond_empty(request, 400);
    return;
  };
  let limit = limit.unwrap_or(DEFAULT_LIMIT);
  if !(1..=MAX_NEIGHBORS_DEPTH).contains(&depth) || !(1..=MAX_IMPACT_LIMIT).contains(&limit) {
    respond_empty(request, 400);
    return;
  }
  let root = root_param(query);
  let blast = graphs.blast_radius(&id, depth, None, limit, root.as_deref());
  let body = blast.and_then(|blast| graphs.answer_json(root.as_deref(), &blast));
  respond_json(request, body);
}

fn handle_callers(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(id) = query_param(query, "id") else {
    respond_empty(request, 400);
    return;
  };
  if id.trim().is_empty() {
    respond_empty(request, 400);
    return;
  }
  let Some(depth) = query_usize(query, "depth") else {
    respond_empty(request, 400);
    return;
  };
  let depth = depth.unwrap_or(1);
  let Some(limit) = query_usize(query, "limit") else {
    respond_empty(request, 400);
    return;
  };
  let limit = limit.unwrap_or(DEFAULT_LIMIT);
  if !(1..=2).contains(&depth) || limit == 0 || limit > MAX_IMPACT_LIMIT {
    respond_empty(request, 400);
    return;
  }
  let overlay = callers_overlay(graphs, &id, depth, limit, root_param(query).as_deref());
  let body = overlay.and_then(|value| graphs.answer_json(None, &value));
  respond_json(request, body);
}

/// Additive: the same payload as `/api/callers` but up to 3 hops, so the card
/// can render a textual caller chain. `/api/callers` keeps its 1..=2 contract.
fn handle_callers_tree(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(id) = query_param(query, "id") else {
    respond_empty(request, 400);
    return;
  };
  if id.trim().is_empty() {
    respond_empty(request, 400);
    return;
  }
  let Some(depth) = query_usize(query, "depth") else {
    respond_empty(request, 400);
    return;
  };
  let depth = depth.unwrap_or(2);
  let Some(limit) = query_usize(query, "limit") else {
    respond_empty(request, 400);
    return;
  };
  let limit = limit.unwrap_or(DEFAULT_LIMIT);
  if !(1..=3).contains(&depth) || limit == 0 || limit > MAX_IMPACT_LIMIT {
    respond_empty(request, 400);
    return;
  }
  let overlay = callers_overlay(graphs, &id, depth, limit, root_param(query).as_deref());
  let body = overlay.and_then(|value| graphs.answer_json(None, &value));
  respond_json(request, body);
}

/// Existing `callers` plus the incoming-CALLS subgraph. Only additive fields:
/// the old `symbol`/`callers` payload keeps its shape.
fn callers_overlay(
  graphs: &mut MultiGraph,
  name: &str,
  depth: usize,
  limit: usize,
  root: Option<&str>,
) -> Result<Value> {
  let callers = graphs.callers(name, limit, root)?;
  let resolved = callers.symbol.resolved_id.clone();
  let mut value = serde_json::to_value(&callers)?;
  let object = value
    .as_object_mut()
    .expect("CallersResponse serializes to an object");
  let (nodes, edges, partial, omitted) = match resolved {
    Some(id) => {
      let blast = graphs.blast_radius(&id, depth, Some(vec!["CALLS".to_owned()]), limit, root)?;
      (
        serde_json::to_value(&blast.nodes)?,
        serde_json::to_value(&blast.edges)?,
        blast.omitted_by_limit > 0,
        blast.omitted_by_limit,
      )
    }
    None => (json!([]), json!([]), false, 0),
  };
  object.insert("depth".to_owned(), json!(depth));
  object.insert("nodes".to_owned(), nodes);
  object.insert("edges".to_owned(), edges);
  object.insert("partial".to_owned(), json!(partial));
  object.insert("omitted_by_limit".to_owned(), json!(omitted));
  object.insert("note".to_owned(), json!(CALLERS_OVERLAY_NOTE));
  Ok(value)
}

fn handle_impact(graphs: &mut MultiGraph, state: &VisualizeState, request: Request, query: &str) {
  let files: Vec<String> = collect_values(query, "files");
  if files.is_empty() || files.len() > MAX_IMPACT_FILES {
    respond_empty(request, 400);
    return;
  }
  let Some(depth) = query_usize(query, "depth") else {
    respond_empty(request, 400);
    return;
  };
  let depth = depth.unwrap_or(DEFAULT_IMPACT_DEPTH);
  let Some(limit) = query_usize(query, "limit") else {
    respond_empty(request, 400);
    return;
  };
  let limit = limit.unwrap_or(DEFAULT_LIMIT);
  if !(1..=MAX_NEIGHBORS_DEPTH).contains(&depth) || !(1..=MAX_IMPACT_LIMIT).contains(&limit) {
    respond_empty(request, 400);
    return;
  }
  let include_tests = query_bool(query, "include_tests").unwrap_or(false);
  let base_dir = state.base_dir.clone();
  let root = root_param(query);
  let impact = ImpactQuery {
    files,
    depth,
    limit,
    include_tests,
    base_dir,
    sources: vec!["files".to_owned()],
  };
  let response = graphs.impact(&impact, root.as_deref());
  let body = response.and_then(|response| graphs.answer_json(root.as_deref(), &response));
  respond_json(request, body);
}

fn handle_path(graphs: &mut MultiGraph, request: Request, query: &str) {
  let (Some(from), Some(to)) = (query_param(query, "from"), query_param(query, "to")) else {
    respond_empty(request, 400);
    return;
  };
  if from.is_empty() || to.is_empty() {
    respond_empty(request, 400);
    return;
  }
  let kinds = {
    let list = collect_list(query, "kinds");
    if list.is_empty() {
      None
    } else {
      Some(list)
    }
  };
  let direction = match query_param(query, "direction").as_deref() {
    None | Some("") | Some("out") => PathDirection::Out,
    Some("in") => PathDirection::In,
    Some("both") => PathDirection::Both,
    Some(_) => {
      respond_empty(request, 400);
      return;
    }
  };
  let Some(max_hops) = query_usize(query, "max_hops") else {
    respond_empty(request, 400);
    return;
  };
  let max_hops = max_hops.unwrap_or(DEFAULT_PATH_HOPS);
  if !(1..=MAX_PATH_HOPS).contains(&max_hops) {
    respond_empty(request, 400);
    return;
  }
  let root = root_param(query);
  let response = graphs.shortest_path(&from, &to, kinds, direction, max_hops, root.as_deref());
  let body = response.and_then(|response| graphs.answer_json(root.as_deref(), &response));
  respond_json(request, body);
}

fn handle_module_path(graphs: &mut MultiGraph, request: Request, query: &str) {
  let (Some(from), Some(to)) = (query_param(query, "from"), query_param(query, "to")) else {
    respond_empty(request, 400);
    return;
  };
  let root = root_param(query);
  let path = graphs.module_path(&from, &to, root.as_deref());
  let body = path.and_then(|path| graphs.answer_json(root.as_deref(), &path));
  respond_json(request, body);
}

fn handle_open(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(rel) = query_param(query, "path") else {
    respond_empty(request, 400);
    return;
  };
  let root_filter = root_param(query);
  let root = root_filter
    .as_deref()
    .and_then(|filter| graphs.selected_roots(Some(filter)).into_iter().next())
    .map(PathBuf::from)
    .or_else(|| graphs.repo_root().map(Path::to_path_buf));
  let Some(root) = root else {
    respond_text(
      request,
      200,
      "application/json",
      r#"{"opened":false,"reason":"missing"}"#,
    );
    return;
  };
  let line = query_param(query, "line").and_then(|raw| raw.parse::<u32>().ok());
  let Some(file) = repo_file(&root, &rel) else {
    respond_text(
      request,
      400,
      "application/json",
      r#"{"opened":false,"reason":"outside"}"#,
    );
    return;
  };
  if !file.is_file() {
    respond_text(
      request,
      200,
      "application/json",
      r#"{"opened":false,"reason":"missing"}"#,
    );
    return;
  }
  let opened = launch_editor(&file, line);
  let body = if opened {
    r#"{"opened":true}"#
  } else {
    r#"{"opened":false,"reason":"editor"}"#
  };
  respond_text(request, 200, "application/json", body);
}

fn repo_file(root: &Path, rel: &str) -> Option<PathBuf> {
  if rel.is_empty() || rel.contains('\0') {
    return None;
  }
  let relative = Path::new(rel);
  if relative.is_absolute()
    || relative
      .components()
      .any(|part| matches!(part, std::path::Component::ParentDir))
  {
    return None;
  }
  let root = root.canonicalize().ok()?;
  let joined = root.join(relative);
  joined.starts_with(&root).then_some(joined)
}

fn launch_editor(path: &Path, line: Option<u32>) -> bool {
  let spec = match line {
    Some(line) => format!("{}:{line}", path.display()),
    None => path.display().to_string(),
  };
  let mut cursor = Command::new("cursor");
  cursor.arg("-g").arg(&spec);
  if spawn_editor(cursor) {
    return true;
  }
  let mut code = Command::new("code");
  code.arg("-g").arg(&spec);
  if spawn_editor(code) {
    return true;
  }
  let mut open = Command::new("open");
  open.arg("-a").arg("Cursor").arg(path);
  spawn_editor(open)
}

fn spawn_editor(mut command: Command) -> bool {
  let Ok(child) = command
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn()
  else {
    return false;
  };
  thread::spawn(move || {
    let _ = child.wait_with_output();
  });
  true
}

fn handle_boundaries(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(id) = query_param(query, "id") else {
    respond_empty(request, 400);
    return;
  };
  let root = root_param(query);
  let boundaries = graphs.boundaries(&id, DEFAULT_LIMIT, 0, root.as_deref());
  let body = boundaries.and_then(|boundaries| graphs.answer_json(root.as_deref(), &boundaries));
  respond_json(request, body);
}

fn split_path_query(url: &str) -> (&str, &str) {
  match url.split_once('?') {
    Some((path, query)) => (path, query),
    None => (url, ""),
  }
}

fn query_param(query: &str, key: &str) -> Option<String> {
  if query.is_empty() {
    return None;
  }
  for pair in query.split('&') {
    if pair.is_empty() {
      continue;
    }
    let (raw_key, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
    if percent_decode(raw_key) == key {
      return Some(percent_decode(raw_value));
    }
  }
  None
}

/// Optional workspace repo filter. Empty values mean "all repositories".
fn root_param(query: &str) -> Option<String> {
  query_param(query, "root").filter(|root| !root.trim().is_empty())
}

/// Every value of one query key (repeatable parameters).
fn query_values(query: &str, key: &str) -> Vec<String> {
  let mut out = Vec::new();
  if query.is_empty() {
    return out;
  }
  for pair in query.split('&') {
    if pair.is_empty() {
      continue;
    }
    let (raw_key, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
    if percent_decode(raw_key) == key {
      out.push(percent_decode(raw_value));
    }
  }
  out
}

/// All values of `key`, split on commas and trimmed. Empty entries are dropped.
fn collect_values(query: &str, key: &str) -> Vec<String> {
  query_values(query, key)
    .iter()
    .flat_map(|value| value.split(','))
    .map(str::trim)
    .filter(|value| !value.is_empty())
    .map(str::to_owned)
    .collect()
}

/// `kinds=CALLS,IMPORTS` → uppercase labels.
fn collect_list(query: &str, key: &str) -> Vec<String> {
  collect_values(query, key)
    .into_iter()
    .map(|value| value.to_ascii_uppercase())
    .collect()
}

/// `None` when the parameter is absent or empty; `Some(None)` on a bad number
/// so callers can answer 400 instead of silently using the default.
fn query_usize(query: &str, key: &str) -> Option<Option<usize>> {
  match query_param(query, key) {
    None => Some(None),
    Some(raw) if raw.is_empty() => Some(None),
    Some(raw) => raw.parse::<usize>().ok().map(Some),
  }
}

fn query_bool(query: &str, key: &str) -> Option<bool> {
  match query_param(query, key) {
    None => None,
    Some(raw) => match raw.to_ascii_lowercase().as_str() {
      "1" | "true" | "yes" | "on" => Some(true),
      "0" | "false" | "no" | "off" => Some(false),
      _ => None,
    },
  }
}

fn percent_decode(input: &str) -> String {
  let bytes = input.as_bytes();
  let mut out = Vec::with_capacity(bytes.len());
  let mut index = 0;
  while index < bytes.len() {
    match bytes[index] {
      b'+' => {
        out.push(b' ');
        index += 1;
      }
      b'%' if index + 2 < bytes.len() => {
        let hex = &input[index + 1..index + 3];
        if let Ok(byte) = u8::from_str_radix(hex, 16) {
          out.push(byte);
          index += 3;
        } else {
          out.push(b'%');
          index += 1;
        }
      }
      byte => {
        out.push(byte);
        index += 1;
      }
    }
  }
  String::from_utf8_lossy(&out).into_owned()
}

fn respond_text(request: Request, status: u16, content_type: &'static str, body: &str) {
  let response = Response::from_string(body.to_owned())
    .with_status_code(status)
    .with_header(content_type_header(content_type));
  if let Err(err) = request.respond(response) {
    eprintln!("visualize: {err}");
  }
}

fn respond_json(request: Request, body: Result<String>) {
  match body {
    Ok(body) => respond_text(request, 200, "application/json; charset=utf-8", &body),
    Err(err) => respond_text(request, 500, "text/plain; charset=utf-8", &err.to_string()),
  }
}

fn respond_empty(request: Request, status: u16) {
  if let Err(err) = request.respond(Response::empty(status)) {
    eprintln!("visualize: {err}");
  }
}

fn content_type_header(value: &'static str) -> Header {
  Header::from_bytes(b"Content-Type", value.as_bytes()).expect("content type")
}

#[cfg(test)]
mod tests {
  use super::{escape_json_for_script, looks_like_wsl, render_html, DEFAULT_INIT_JSON};
  use serde_json::json;

  #[test]
  fn wsl_kernel_release_is_recognized() {
    assert!(looks_like_wsl("5.15.153.1-microsoft-standard-WSL2\n"));
    assert!(!looks_like_wsl("6.8.0-generic\n"));
  }

  #[test]
  fn init_marker_matches_the_default_constant() {
    assert!(super::HTML.contains(DEFAULT_INIT_JSON));
  }

  #[test]
  fn render_html_escapes_script_closer() {
    let init = json!({
      "schema": "ctxspan.visualize.v1",
      "impact": null,
      "path": null,
      "callers": null,
      "id": "fn:x::</script><script>alert(1)</script>",
      "amp": "a&b",
    });
    let html = render_html(&init).expect("render");
    let start = html.find("id=\"ctxspan-init\"").expect("marker");
    let end = start + html[start..].find("</script>").expect("closing tag");
    let block = &html[start..end];
    assert!(block.contains("\\u003c/script"), "{block}");
    assert!(block.contains("\\u003e"), "{block}");
    assert!(block.contains("\\u0026"), "{block}");
    assert!(
      !block.contains("</script"),
      "raw closer inside init: {block}"
    );
    assert!(
      !block.contains("<script"),
      "raw opener inside init: {block}"
    );
  }

  #[test]
  fn escape_covers_line_separators() {
    let escaped = escape_json_for_script("a\u{2028}b\u{2029}c");
    assert_eq!(escaped, "a\\u2028b\\u2029c");
  }
}
