#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use assert_cmd::cargo::{cargo_bin, cargo_bin_cmd};
use predicates::prelude::*;
use serde_json::{json, Value};

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root, spawn_ctxspan};

fn temp_repo() -> std::path::PathBuf {
  isolated_work_dir("serve-no-db")
}

#[test]
fn serve_fails_without_graph_db() {
  let repo = temp_repo();

  ctxspan_cmd(&repo).arg("init").assert().success();

  ctxspan_cmd(&repo)
    .arg("serve")
    .assert()
    .failure()
    .stderr(predicate::str::contains("graph database not found"));

  cleanup_work_dir(&repo);
}

fn copy_dir(src: &Path, dst: &Path) {
  fs::create_dir_all(dst).unwrap();
  for entry in fs::read_dir(src).unwrap() {
    let entry = entry.unwrap();
    let name = entry.file_name();
    if name == ".ctxspan" || name == "node_modules" || name == "target" {
      continue;
    }
    let from = entry.path();
    let to = dst.join(&name);
    if entry.file_type().unwrap().is_dir() {
      copy_dir(&from, &to);
    } else {
      fs::copy(&from, &to).unwrap();
    }
  }
}

struct ServeProcess {
  child: Child,
  stdin: ChildStdin,
  lines: Receiver<String>,
  next_id: u64,
}

impl Drop for ServeProcess {
  fn drop(&mut self) {
    let _ = self.child.kill();
    let _ = self.child.wait();
  }
}

impl ServeProcess {
  fn spawn(work: &Path) -> Self {
    let mut child = spawn_ctxspan(work)
      .arg("serve")
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()
      .expect("spawn ctxspan serve");

    let stdout = child.stdout.take().expect("serve stdout");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
      let reader = BufReader::new(stdout);
      for line in reader.lines() {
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

    let stdin = child.stdin.take().expect("serve stdin");
    Self {
      child,
      stdin,
      lines: rx,
      next_id: 1,
    }
  }

  fn write_line(&mut self, value: &Value) {
    writeln!(self.stdin, "{value}").expect("write MCP line");
    self.stdin.flush().expect("flush MCP stdin");
  }

  fn wait_response(&self, id: u64) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
      let remaining = deadline.saturating_duration_since(Instant::now());
      if remaining.is_zero() {
        panic!("timeout waiting for MCP response id={id}");
      }
      let line = self
        .lines
        .recv_timeout(remaining)
        .unwrap_or_else(|e| panic!("serve stdout closed waiting for id={id}: {e}"));
      let value: Value =
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("invalid MCP JSON `{line}`: {e}"));
      if value.get("id").and_then(|v| v.as_u64()) == Some(id) {
        return value;
      }
    }
  }

  fn initialize(&mut self) {
    let id = self.next_id;
    self.next_id += 1;
    self.write_line(&json!({
      "jsonrpc": "2.0",
      "id": id,
      "method": "initialize",
      "params": {
        "protocolVersion": "2024-11-05",
        "capabilities": {},
        "clientInfo": { "name": "ctxspan-e2e", "version": "0.0.0" }
      }
    }));
    let resp = self.wait_response(id);
    assert!(resp.get("result").is_some(), "initialize failed: {resp}");
    self.write_line(&json!({
      "jsonrpc": "2.0",
      "method": "notifications/initialized"
    }));
  }

  fn call_tool(&mut self, name: &str, arguments: Value) -> Value {
    let id = self.next_id;
    self.next_id += 1;
    self.write_line(&json!({
      "jsonrpc": "2.0",
      "id": id,
      "method": "tools/call",
      "params": { "name": name, "arguments": arguments }
    }));
    let resp = self.wait_response(id);
    if let Some(err) = resp.get("error") {
      panic!("tools/call {name} JSON-RPC error: {err}");
    }
    let result = resp
      .get("result")
      .unwrap_or_else(|| panic!("no result: {resp}"));
    if result.get("isError").and_then(|v| v.as_bool()) == Some(true) {
      panic!("tools/call {name} tool error: {result}");
    }
    let text = result
      .get("content")
      .and_then(|c| c.as_array())
      .and_then(|arr| arr.first())
      .and_then(|block| block.get("text"))
      .and_then(|t| t.as_str())
      .unwrap_or_else(|| panic!("missing text content: {resp}"));
    serde_json::from_str(text)
      .unwrap_or_else(|e| panic!("tool {name} payload not JSON `{text}`: {e}"))
  }
}

#[test]
fn serve_reloads_petgraph_after_index() {
  let work = isolated_work_dir("serve-reload");
  copy_dir(&repo_root().join("fixtures/rust-mini"), &work);

  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();

  ctxspan_cmd(&work).args(["index", "."]).assert().success();

  let mut serve = ServeProcess::spawn(&work);
  serve.initialize();

  let first_stats = serve.call_tool("stats", json!({}));
  let serve_started_at = first_stats["serve_started_at"]
    .as_i64()
    .expect("serve_started_at on first stats");
  let first_memory_loaded_at = first_stats["memory_loaded_at"]
    .as_i64()
    .expect("memory_loaded_at on first stats");
  assert!(serve_started_at > 0);
  assert!(first_memory_loaded_at > 0);

  let missing_find = serve.call_tool("find", json!({ "name": "missing_probe" }));
  assert_eq!(missing_find["status"], "not_found", "{missing_find}");
  assert!(missing_find["next_step"].is_string(), "{missing_find}");

  let missing_route = serve.call_tool(
    "route_to_data",
    json!({ "name": "gql:Query.missing_probe" }),
  );
  assert_eq!(missing_route["status"], "not_found", "{missing_route}");
  assert!(missing_route["next_step"].is_string(), "{missing_route}");

  let missing = serve.call_tool("blast_radius", json!({ "name": "after_reload_probe" }));
  assert!(
    missing.get("origin").and_then(|v| v.as_str()).is_none(),
    "new fn must not exist before second index: {missing}"
  );

  thread::sleep(Duration::from_millis(1100));

  let lib_rs = work.join("src/lib.rs");
  let mut src = fs::read_to_string(&lib_rs).expect("read rust-mini lib.rs");
  src.push_str("\npub fn after_reload_probe() {}\n");
  fs::write(&lib_rs, src).expect("append after_reload_probe");

  ctxspan_cmd(&work).args(["index", "."]).assert().success();

  let blast = serve.call_tool("blast_radius", json!({ "name": "after_reload_probe" }));
  let origin = blast.get("origin").and_then(|v| v.as_str()).unwrap_or("");
  let nodes = blast
    .get("nodes")
    .and_then(|v| v.as_array())
    .cloned()
    .unwrap_or_default();
  let saw_new_fn = origin.contains("after_reload_probe")
    || nodes.iter().any(|n| {
      n.get("id")
        .and_then(|id| id.as_str())
        .is_some_and(|id| id.contains("after_reload_probe"))
        || n.get("name").and_then(|name| name.as_str()) == Some("after_reload_probe")
    });
  assert!(
    saw_new_fn,
    "blast_radius after re-index must include after_reload_probe: {blast}"
  );

  let second_stats = serve.call_tool("stats", json!({}));
  let second_started = second_stats["serve_started_at"]
    .as_i64()
    .expect("serve_started_at on second stats");
  let second_memory = second_stats["memory_loaded_at"]
    .as_i64()
    .expect("memory_loaded_at on second stats");
  let new_indexed_at = second_stats["indexed_at"]
    .as_i64()
    .expect("indexed_at on second stats");
  assert_eq!(
    second_started, serve_started_at,
    "serve_started_at must stay the first-open timestamp"
  );
  assert!(
    second_memory >= new_indexed_at || second_memory > first_memory_loaded_at,
    "memory_loaded_at={second_memory} indexed_at={new_indexed_at} first_memory={first_memory_loaded_at}"
  );

  drop(serve);
  cleanup_work_dir(&work);
}

#[test]
fn serve_coverage_reports_holes() {
  let work = isolated_work_dir("serve-coverage");
  let fixture = repo_root().join("fixtures/v0.6-coverage");

  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();

  let mut serve = ServeProcess::spawn(&work);
  serve.initialize();

  let json = serve.call_tool("coverage", json!({}));
  let table_holes = json["summary"]["table_without_reads_writes"]
    .as_u64()
    .expect("table_without_reads_writes");
  assert!(table_holes >= 1, "MCP coverage unused table: {json}");
  let holes = json["holes"].as_array().expect("holes array");
  assert!(
    holes
      .iter()
      .any(|h| h["id"] == "table:public.orphans" && h["missing"] == "READS|WRITES"),
    "MCP coverage must list table:public.orphans: {json}"
  );

  drop(serve);
  cleanup_work_dir(&work);
}
