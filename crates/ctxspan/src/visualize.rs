use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use anyhow::{bail, Result};
use ctxspan_core::{
  GraphMeta, MultiGraph, DEFAULT_BLAST_RADIUS_DEPTH, DEFAULT_LIMIT, DEFAULT_NEIGHBORS_DEPTH,
  DEFAULT_ROUTE_TO_DATA_DEPTH, MAX_NEIGHBORS_DEPTH,
};
use tiny_http::{Header, Method, Request, Response, Server};

const HTML: &str = include_str!("../assets/visualize.html");
const CSS: &str = include_str!("../assets/visualize.css");
const JS: &str = include_str!("../assets/cytoscape.min.js");

pub fn run_visualize(meta: &GraphMeta, no_open: bool) -> Result<()> {
  if !meta.graph_db.is_file() {
    bail!(
      "graph database not found at {}; run `ctxspan index` first",
      meta.graph_db.display()
    );
  }

  let mut graphs = MultiGraph::open_metas(vec![meta.clone()])?;
  let server =
    Server::http("127.0.0.1:0").map_err(|err| anyhow::anyhow!("listen on 127.0.0.1: {err}"))?;
  let port = match server.server_addr().to_ip() {
    Some(addr) => addr.port(),
    None => bail!("visualize listened on a non-TCP address"),
  };
  let url = format!("http://127.0.0.1:{port}/");
  println!("{url}");
  io::stdout().flush()?;
  if !no_open {
    open_browser(&url);
  }

  for request in server.incoming_requests() {
    handle(&mut graphs, request);
  }
  Ok(())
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

fn handle(graphs: &mut MultiGraph, mut request: Request) {
  let _ = io::copy(request.as_reader(), &mut io::sink());
  if request.method() != &Method::Get {
    respond_empty(request, 404);
    return;
  }
  let url = request.url().to_owned();
  let (path, query) = split_path_query(&url);
  match path {
    "/" => respond_text(request, 200, "text/html; charset=utf-8", HTML),
    "/visualize.css" => respond_text(request, 200, "text/css; charset=utf-8", CSS),
    "/cytoscape.min.js" => respond_text(request, 200, "text/javascript; charset=utf-8", JS),
    "/api/meta" => {
      let stats = graphs.stats(None);
      let body = stats.and_then(|stats| graphs.answer_json(None, &stats));
      respond_json(request, body);
    }
    "/api/find" => handle_find(graphs, request, query),
    "/api/neighbors" => handle_neighbors(graphs, request, query),
    "/api/cycles" => handle_cycles(graphs, request, query),
    "/api/hubs" => handle_hubs(graphs, request),
    "/api/route" => handle_route(graphs, request, query),
    "/api/coverage" => handle_coverage(graphs, request),
    "/api/boundaries" => handle_boundaries(graphs, request, query),
    "/api/modules" => handle_modules(graphs, request),
    "/api/blast" => handle_blast(graphs, request, query),
    "/api/callers" => handle_callers(graphs, request, query),
    "/api/module-path" => handle_module_path(graphs, request, query),
    "/api/open" => handle_open(graphs, request, query),
    _ => respond_empty(request, 404),
  }
}

fn handle_find(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(q) = query_param(query, "q") else {
    respond_empty(request, 400);
    return;
  };
  let found = graphs.find(&q, DEFAULT_LIMIT, None);
  let body = found.and_then(|found| graphs.answer_json(None, &found));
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
  let neighbors = graphs.neighbors(&id, depth, kinds, DEFAULT_LIMIT, None);
  let body = neighbors.and_then(|neighbors| graphs.answer_json(None, &neighbors));
  respond_json(request, body);
}

fn handle_cycles(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(kind) = query_param(query, "kind") else {
    respond_empty(request, 400);
    return;
  };
  let cycles = graphs.cycles(&kind, DEFAULT_LIMIT, None);
  let body = cycles.and_then(|cycles| graphs.answer_json(None, &cycles));
  respond_json(request, body);
}

fn handle_hubs(graphs: &mut MultiGraph, request: Request) {
  let hubs = graphs.hubs(None);
  let body = hubs.and_then(|hubs| graphs.answer_json(None, &hubs));
  respond_json(request, body);
}

fn handle_route(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(id) = query_param(query, "id") else {
    respond_empty(request, 400);
    return;
  };
  let route = graphs.route_to_data(&id, DEFAULT_ROUTE_TO_DATA_DEPTH, None, DEFAULT_LIMIT, None);
  let body = route.and_then(|route| graphs.answer_json(None, &route));
  respond_json(request, body);
}

fn handle_coverage(graphs: &mut MultiGraph, request: Request) {
  let coverage = graphs.coverage(DEFAULT_LIMIT, None);
  let body = coverage.and_then(|coverage| graphs.answer_json(None, &coverage));
  respond_json(request, body);
}

fn handle_modules(graphs: &mut MultiGraph, request: Request) {
  let modules = graphs.modules(DEFAULT_LIMIT, None);
  let body = modules.and_then(|modules| graphs.answer_json(None, &modules));
  respond_json(request, body);
}

fn handle_blast(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(id) = query_param(query, "id") else {
    respond_empty(request, 400);
    return;
  };
  let blast = graphs.blast_radius(&id, DEFAULT_BLAST_RADIUS_DEPTH, None, DEFAULT_LIMIT, None);
  let body = blast.and_then(|blast| graphs.answer_json(None, &blast));
  respond_json(request, body);
}

fn handle_callers(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(id) = query_param(query, "id") else {
    respond_empty(request, 400);
    return;
  };
  let callers = graphs.callers(&id, DEFAULT_LIMIT, None);
  let body = callers.and_then(|callers| graphs.answer_json(None, &callers));
  respond_json(request, body);
}

fn handle_module_path(graphs: &mut MultiGraph, request: Request, query: &str) {
  let (Some(from), Some(to)) = (query_param(query, "from"), query_param(query, "to")) else {
    respond_empty(request, 400);
    return;
  };
  let path = graphs.module_path(&from, &to, None);
  let body = path.and_then(|path| graphs.answer_json(None, &path));
  respond_json(request, body);
}

fn handle_open(graphs: &mut MultiGraph, request: Request, query: &str) {
  let Some(rel) = query_param(query, "path") else {
    respond_empty(request, 400);
    return;
  };
  let Some(root) = graphs.repo_root() else {
    respond_text(
      request,
      200,
      "application/json",
      r#"{"opened":false,"reason":"missing"}"#,
    );
    return;
  };
  let line = query_param(query, "line").and_then(|raw| raw.parse::<u32>().ok());
  let Some(file) = repo_file(root, &rel) else {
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
  let boundaries = graphs.boundaries(&id, DEFAULT_LIMIT, None);
  let body = boundaries.and_then(|boundaries| graphs.answer_json(None, &boundaries));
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
  use super::looks_like_wsl;

  #[test]
  fn wsl_kernel_release_is_recognized() {
    assert!(looks_like_wsl("5.15.153.1-microsoft-standard-WSL2\n"));
    assert!(!looks_like_wsl("6.8.0-generic\n"));
  }
}
