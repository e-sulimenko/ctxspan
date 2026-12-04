#[path = "common/mod.rs"]
mod common;

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use predicates::prelude::*;
use serde_json::Value;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, spawn_ctxspan};
use ctxspan_core::{Edge, ExtractResult, GraphStore, Node};

#[test]
fn visualize_fails_without_graph_db() {
  let repo = isolated_work_dir("visualize-no-db");
  ctxspan_cmd(&repo).arg("init").assert().success();
  ctxspan_cmd(&repo)
    .arg("visualize")
    .assert()
    .failure()
    .stderr(predicate::str::contains("graph database not found"));
  cleanup_work_dir(&repo);
}

#[test]
fn visualize_serves_cycle_find_and_page() {
  let work = isolated_work_dir("visualize-http");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_cycle_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, body) = http_get(&viz.url, "/api/cycles?kind=CALLS");
  assert_eq!(status, 200, "{body}");
  assert!(body.contains("fn:viz::alpha"), "{body}");
  assert!(body.contains("fn:viz::beta"), "{body}");

  let (status, body) = http_get(&viz.url, "/api/callers?id=fn:viz::alpha");
  assert_eq!(status, 200, "{body}");
  assert!(body.contains("fn:viz::beta"), "{body}");

  let (status, body) = http_get(
    &viz.url,
    "/api/module-path?from=fn:viz::alpha&to=fn:viz::beta",
  );
  assert_eq!(status, 200, "{body}");
  assert!(body.contains("\"status\":\"same\""), "{body}");

  let (status, _) = http_get(&viz.url, "/api/open?path=../secret");
  assert_eq!(status, 400);

  let (status, body) = http_get(&viz.url, "/api/find?q=viz_alpha");
  assert_eq!(status, 200, "{body}");
  assert!(body.contains("viz_alpha"), "{body}");

  let (status, body) = http_get(&viz.url, "/");
  assert_eq!(status, 200, "GET / failed");
  assert!(
    body.contains("cytoscape.min.js") || body.contains("type=\"search\""),
    "GET / is not the visualizer:\n{body}"
  );
  assert!(
    body.contains("Оставить отмеченные"),
    "node card is missing from the page:\n{body}"
  );

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_serves_hubs_route_coverage_and_boundaries() {
  let work = isolated_work_dir("visualize-slice2");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);

  let (status, body) = http_get(&viz.url, "/api/hubs");
  assert_eq!(status, 200, "{body}");
  let hubs: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  let most = hubs["most_called"]
    .as_array()
    .unwrap_or_else(|| panic!("most_called missing: {body}"));
  assert_eq!(most[0]["id"], "fn:hub::many", "{body}");
  let one_at = most
    .iter()
    .position(|hub| hub["id"] == "fn:hub::one")
    .unwrap_or_else(|| panic!("fn:hub::one missing from most_called: {body}"));
  assert!(one_at > 0, "{body}");

  let (status, body) = http_get(&viz.url, "/api/route?id=route:viz");
  assert_eq!(status, 200, "{body}");
  assert!(body.contains("route:viz"), "{body}");
  assert!(body.contains("table:public.viz"), "{body}");

  let (status, body) = http_get(&viz.url, "/api/coverage");
  assert_eq!(status, 200, "{body}");
  let coverage: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert!(
    coverage.get("holes").and_then(Value::as_array).is_some(),
    "{body}"
  );

  let (status, body) = http_get(&viz.url, "/api/boundaries?id=pkg:pg");
  assert_eq!(status, 200, "{body}");
  let boundaries: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert!(boundaries.get("imported_by").is_some(), "{body}");
  assert!(boundaries.get("imports").is_some(), "{body}");

  let (status, body) = http_get(&viz.url, "/api/blast?id=table:public.viz");
  assert_eq!(status, 200, "{body}");
  assert!(body.contains("fn:viz::read_rows"), "{body}");
  assert!(body.contains("route:viz"), "{body}");
  assert!(body.contains("advisory"), "{body}");

  drop(viz);
  cleanup_work_dir(&work);
}

fn write_slice_graph(work: &std::path::Path) {
  let db = work.join(".ctxspan").join("graph.db");
  let mut store = GraphStore::open(&db).expect("open graph.db");
  let result = ExtractResult {
    nodes: vec![
      Node {
        id: "fn:hub::many".to_owned(),
        kind: "fn".to_owned(),
        name: Some("hub_many".to_owned()),
        path: Some("src/hub.rs".to_owned()),
        line: Some(3),
      },
      Node {
        id: "fn:hub::one".to_owned(),
        kind: "fn".to_owned(),
        name: Some("hub_one".to_owned()),
        path: Some("src/hub.rs".to_owned()),
        line: Some(10),
      },
      Node {
        id: "fn:hub::a".to_owned(),
        kind: "fn".to_owned(),
        name: Some("hub_a".to_owned()),
        path: Some("src/hub.rs".to_owned()),
        line: Some(20),
      },
      Node {
        id: "fn:hub::b".to_owned(),
        kind: "fn".to_owned(),
        name: Some("hub_b".to_owned()),
        path: Some("src/hub.rs".to_owned()),
        line: Some(30),
      },
      Node {
        id: "fn:hub::c".to_owned(),
        kind: "fn".to_owned(),
        name: Some("hub_c".to_owned()),
        path: Some("src/hub.rs".to_owned()),
        line: Some(40),
      },
      Node {
        id: "fn:hub::d".to_owned(),
        kind: "fn".to_owned(),
        name: Some("hub_d".to_owned()),
        path: Some("src/hub.rs".to_owned()),
        line: Some(50),
      },
      Node {
        id: "route:viz".to_owned(),
        kind: "route".to_owned(),
        name: Some("GET /viz".to_owned()),
        path: Some("src/http.rs".to_owned()),
        line: Some(8),
      },
      Node {
        id: "fn:viz::read_rows".to_owned(),
        kind: "fn".to_owned(),
        name: Some("read_rows".to_owned()),
        path: Some("src/http.rs".to_owned()),
        line: Some(14),
      },
      Node {
        id: "table:public.viz".to_owned(),
        kind: "table".to_owned(),
        name: Some("viz".to_owned()),
        path: Some("db/schema.sql".to_owned()),
        line: Some(2),
      },
    ],
    edges: vec![
      Edge::new("fn:hub::a", "fn:hub::many", "CALLS", 1.0),
      Edge::new("fn:hub::b", "fn:hub::many", "CALLS", 1.0),
      Edge::new("fn:hub::c", "fn:hub::many", "CALLS", 1.0),
      Edge::new("fn:hub::d", "fn:hub::one", "CALLS", 1.0),
      Edge::new("route:viz", "fn:viz::read_rows", "HANDLES", 1.0),
      Edge::new("fn:viz::read_rows", "table:public.viz", "READS", 1.0),
    ],
  };
  store.upsert_graph(&result, "test").expect("upsert slice");
}

fn write_cycle_graph(work: &std::path::Path) {
  let db = work.join(".ctxspan").join("graph.db");
  let mut store = GraphStore::open(&db).expect("open graph.db");
  let result = ExtractResult {
    nodes: vec![
      Node {
        id: "fn:viz::alpha".to_owned(),
        kind: "fn".to_owned(),
        name: Some("viz_alpha".to_owned()),
        path: Some("src/viz.rs".to_owned()),
        line: Some(4),
      },
      Node {
        id: "fn:viz::beta".to_owned(),
        kind: "fn".to_owned(),
        name: Some("viz_beta".to_owned()),
        path: Some("src/viz.rs".to_owned()),
        line: Some(11),
      },
    ],
    edges: vec![
      Edge::new("fn:viz::alpha", "fn:viz::beta", "CALLS", 1.0),
      Edge::new("fn:viz::beta", "fn:viz::alpha", "CALLS", 1.0),
    ],
  };
  store.upsert_graph(&result, "test").expect("upsert cycle");
}

struct VisualizeProcess {
  child: Child,
  url: String,
}

impl Drop for VisualizeProcess {
  fn drop(&mut self) {
    let _ = self.child.kill();
    let _ = self.child.wait();
  }
}

impl VisualizeProcess {
  fn spawn(work: &std::path::Path) -> Self {
    let mut child = spawn_ctxspan(work)
      .args(["visualize", "--no-open"])
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()
      .expect("spawn ctxspan visualize");
    let url = wait_url(&mut child);
    Self { child, url }
  }
}

fn wait_url(child: &mut Child) -> String {
  let stdout = child.stdout.take().expect("visualize stdout");
  let stderr = child.stderr.take().expect("visualize stderr");
  let (tx, rx) = mpsc::channel();
  thread::spawn(move || {
    for line in BufReader::new(stdout).lines() {
      match line {
        Ok(line) => {
          if tx.send(line).is_err() {
            break;
          }
        }
        Err(_) => break,
      }
    }
  });
  let (err_tx, err_rx) = mpsc::channel();
  thread::spawn(move || {
    let mut text = String::new();
    let _ = BufReader::new(stderr).read_to_string(&mut text);
    let _ = err_tx.send(text);
  });

  let deadline = Instant::now() + Duration::from_secs(20);
  loop {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
      let err = err_rx.try_recv().unwrap_or_default();
      panic!("timeout waiting for visualize URL; stderr: {err}");
    }
    if let Some(status) = child.try_wait().expect("poll visualize") {
      let err = err_rx
        .recv_timeout(Duration::from_secs(1))
        .unwrap_or_default();
      panic!("visualize exited {status}; stderr: {err}");
    }
    match rx.recv_timeout(Duration::from_millis(200)) {
      Ok(line) if line.starts_with("http://127.0.0.1:") => return line,
      Ok(_) => {}
      Err(mpsc::RecvTimeoutError::Timeout) => {}
      Err(mpsc::RecvTimeoutError::Disconnected) => {
        let err = err_rx
          .recv_timeout(Duration::from_secs(1))
          .unwrap_or_default();
        panic!("visualize stdout closed; stderr: {err}");
      }
    }
  }
}

fn http_get(base: &str, path: &str) -> (u16, String) {
  let host = base
    .trim()
    .trim_start_matches("http://")
    .trim_end_matches('/');
  let mut stream = TcpStream::connect(host).unwrap_or_else(|err| panic!("connect {host}: {err}"));
  stream
    .set_read_timeout(Some(Duration::from_secs(5)))
    .unwrap();
  stream
    .set_write_timeout(Some(Duration::from_secs(5)))
    .unwrap();
  let request = format!("GET {path} HTTP/1.0\r\nHost: {host}\r\nConnection: close\r\n\r\n");
  stream
    .write_all(request.as_bytes())
    .unwrap_or_else(|err| panic!("write {path}: {err}"));

  let mut buf = Vec::new();
  loop {
    let mut chunk = [0_u8; 8192];
    match stream.read(&mut chunk) {
      Ok(0) => break,
      Ok(n) => buf.extend_from_slice(&chunk[..n]),
      Err(err) if err.kind() == ErrorKind::WouldBlock || err.kind() == ErrorKind::TimedOut => {
        if buf.is_empty() {
          panic!("timeout reading {path}");
        }
        break;
      }
      Err(err) => panic!("read {path}: {err}"),
    }
  }

  let text = String::from_utf8_lossy(&buf);
  let (head, body) = text
    .split_once("\r\n\r\n")
    .unwrap_or_else(|| panic!("no HTTP headers in response for {path}: {text}"));
  let status = head
    .lines()
    .next()
    .and_then(|line| line.split_whitespace().nth(1))
    .and_then(|code| code.parse().ok())
    .unwrap_or_else(|| panic!("bad status line for {path}: {head}"));
  (status, body.to_owned())
}
