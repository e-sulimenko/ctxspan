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
    Self::spawn_args(work, &[], &[])
  }

  fn spawn_with(work: &Path, extra: &[&str]) -> Self {
    Self::spawn_args(work, extra, &[])
  }

  fn spawn_with_serve_args(work: &Path, extra: &[&str]) -> Self {
    Self::spawn_args(work, &[], extra)
  }

  fn spawn_args(work: &Path, before: &[&str], after: &[&str]) -> Self {
    let mut child = spawn_ctxspan(work)
      .args(before)
      .arg("serve")
      .args(after)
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

  /// `tools/list` → the `tools` array.
  fn list_tools(&mut self) -> Vec<Value> {
    let id = self.next_id;
    self.next_id += 1;
    self.write_line(&json!({
      "jsonrpc": "2.0",
      "id": id,
      "method": "tools/list"
    }));
    let resp = self.wait_response(id);
    resp["result"]["tools"]
      .as_array()
      .cloned()
      .unwrap_or_else(|| panic!("tools/list result without tools array: {resp}"))
  }

  /// Raw tool result object (`result` of `tools/call`), including `isError`.
  fn call_tool_raw(&mut self, name: &str, arguments: Value) -> Value {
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
    resp
      .get("result")
      .cloned()
      .unwrap_or_else(|| panic!("no result: {resp}"))
  }

  /// Tool error text; asserts the result is an error (not a JSON-RPC crash).
  fn call_tool_error(&mut self, name: &str, arguments: Value) -> String {
    let result = self.call_tool_raw(name, arguments);
    assert_eq!(
      result.get("isError").and_then(Value::as_bool),
      Some(true),
      "tools/call {name} must return a tool error: {result}"
    );
    result["content"]
      .as_array()
      .and_then(|blocks| blocks.first())
      .and_then(|block| block["text"].as_str())
      .unwrap_or_else(|| panic!("missing error text: {result}"))
      .to_owned()
  }
}

/// `init` + `index <fixture>` in an isolated work dir.
fn index_into(work: &Path, fixture: &Path) {
  ctxspan_cmd(work)
    .args(["init", "--force"])
    .assert()
    .success();
  ctxspan_cmd(work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();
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

// --- P-02: impact + context -------------------------------------------------

fn impact_context_fixture() -> std::path::PathBuf {
  repo_root().join("fixtures/v0.10-impact")
}

fn affected_ids(json: &Value) -> Vec<String> {
  json["affected"]
    .as_array()
    .expect("affected array")
    .iter()
    .map(|item| item["node"]["id"].as_str().expect("node id").to_owned())
    .collect()
}

fn affected_has(json: &Value, id: &str) -> bool {
  affected_ids(json).iter().any(|item| item == id)
}

#[test]
fn serve_lists_impact_and_context_tools() {
  let work = isolated_work_dir("serve-tools");
  index_into(&work, &impact_context_fixture());

  let mut serve = ServeProcess::spawn(&work);
  serve.initialize();

  let tools = serve.list_tools();
  let names: Vec<String> = tools
    .iter()
    .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
    .collect();
  assert_eq!(names.len(), 15, "MCP tool count: {names:?}");
  for expected in [
    "find",
    "shared",
    "boundaries",
    "callers",
    "callees",
    "references",
    "explain",
    "neighbors",
    "blast_radius",
    "env_usage",
    "route_to_data",
    "coverage",
    "stats",
    "impact",
    "context",
  ] {
    assert!(
      names.iter().any(|name| name == expected),
      "missing tool `{expected}`: {names:?}"
    );
  }

  let impact = tools
    .iter()
    .find(|tool| tool["name"] == "impact")
    .expect("impact tool schema");
  let impact_required: Vec<&str> = impact["inputSchema"]["required"]
    .as_array()
    .expect("impact required")
    .iter()
    .filter_map(Value::as_str)
    .collect();
  assert!(impact_required.contains(&"paths"), "{impact}");

  let context = tools
    .iter()
    .find(|tool| tool["name"] == "context")
    .expect("context tool schema");
  let context_required: Vec<&str> = context["inputSchema"]["required"]
    .as_array()
    .expect("context required")
    .iter()
    .filter_map(Value::as_str)
    .collect();
  assert!(context_required.contains(&"text"), "{context}");

  drop(serve);
  cleanup_work_dir(&work);
}

#[test]
fn serve_impact_returns_route_table_column() {
  let work = isolated_work_dir("serve-impact");
  index_into(&work, &impact_context_fixture());

  let mut serve = ServeProcess::spawn(&work);
  serve.initialize();

  let json = serve.call_tool("impact", json!({ "paths": ["src/users.ts"] }));
  assert_eq!(json["schema"], "ctxspan.impact.v1", "{json}");
  assert_eq!(json["query"]["sources"], json!(["files"]), "{json}");
  assert_eq!(json["query"]["depth"], 3, "{json}");
  assert_eq!(json["query"]["limit"], 50, "{json}");
  assert_eq!(json["query"]["include_tests"], false, "{json}");
  assert!(
    json["summary"]["files_matched"].as_u64().unwrap_or(0) >= 1,
    "{json}"
  );

  for id in [
    "route:POST /api/users",
    "table:public.users",
    "column:public.users.user_id",
  ] {
    assert!(affected_has(&json, id), "missing {id}: {json}");
  }

  for item in json["affected"].as_array().expect("affected array") {
    assert!(item["distance"].is_u64(), "{item}");
    assert!(
      item["via"]
        .as_array()
        .map(|via| !via.is_empty())
        .unwrap_or(false),
      "{item}"
    );
    assert!(item["relation"].is_string(), "{item}");
    assert!(item["severity"].is_string(), "{item}");
    assert!(item["direction"].is_string(), "{item}");
  }

  assert!(!json["advisory"].as_str().unwrap_or_default().is_empty());
  let rendered = serde_json::to_string(&json).unwrap();
  for banned in ["\"safe\"", "безопасно", "\"snippet\"", "\"source\""] {
    assert!(
      !rendered.contains(banned),
      "banned `{banned}` in {rendered}"
    );
  }

  drop(serve);
  cleanup_work_dir(&work);
}

#[test]
fn serve_impact_severity_contract() {
  let work = isolated_work_dir("serve-impact-severity");
  index_into(&work, &impact_context_fixture());

  let mut serve = ServeProcess::spawn(&work);
  serve.initialize();

  let json = serve.call_tool("impact", json!({ "paths": ["src/users.ts"] }));
  let severities = ["low", "medium", "high", "critical"];
  for item in json["affected"].as_array().expect("affected array") {
    let severity = item["severity"].as_str().unwrap_or_default();
    assert!(severities.contains(&severity), "{item}");
  }
  assert!(json["summary"]["worst_severity"].is_string(), "{json}");
  assert_eq!(json["summary"]["worst_severity"], "critical", "{json}");
  assert!(json["checklist"].is_array(), "{json}");
  assert!(!json["checklist"].as_array().unwrap().is_empty(), "{json}");
  for item in json["checklist"].as_array().unwrap() {
    assert!(item["rank"].is_u64(), "{item}");
    assert!(item["why"].is_string(), "{item}");
  }

  drop(serve);
  cleanup_work_dir(&work);
}

#[test]
fn serve_impact_paths_and_limit() {
  let work = isolated_work_dir("serve-impact-paths");
  index_into(&work, &impact_context_fixture());

  let mut serve = ServeProcess::spawn(&work);
  serve.initialize();

  let limited = serve.call_tool("impact", json!({ "paths": ["src/users.ts"], "limit": 1 }));
  assert_eq!(
    limited["affected"].as_array().unwrap().len(),
    1,
    "{limited}"
  );
  assert!(
    limited["summary"]["omitted_by_limit"].as_u64().unwrap_or(0) > 0,
    "{limited}"
  );
  assert_eq!(limited["summary"]["partial"], true, "{limited}");

  let unknown = serve.call_tool("impact", json!({ "paths": ["src/nope.ts"] }));
  assert_eq!(
    unknown["unmatched_files"],
    json!(["src/nope.ts"]),
    "{unknown}"
  );
  assert_eq!(unknown["summary"]["files_matched"], 0, "{unknown}");
  assert!(
    unknown["next_step"]
      .as_str()
      .unwrap_or_default()
      .contains("index"),
    "{unknown}"
  );

  let normalized = serve.call_tool(
    "impact",
    json!({ "paths": ["./src/users.ts", "src\\users.ts"] }),
  );
  let files = normalized["files"].as_array().expect("files array");
  assert_eq!(files.len(), 2, "{normalized}");
  for file in files {
    assert_eq!(file["path"], "src/users.ts", "{normalized}");
    assert_eq!(file["matched_by"], "exact", "{normalized}");
  }
  assert_eq!(normalized["unmatched_files"], json!([]), "{normalized}");

  drop(serve);
  cleanup_work_dir(&work);
}

#[test]
fn serve_impact_validation_errors() {
  let work = isolated_work_dir("serve-impact-errors");
  index_into(&work, &impact_context_fixture());

  let mut serve = ServeProcess::spawn(&work);
  serve.initialize();

  let depth = serve.call_tool_error("impact", json!({ "paths": ["src/users.ts"], "depth": 6 }));
  assert!(depth.contains("exceeds maximum 5"), "{depth}");

  for limit in [0, 501] {
    let text = serve.call_tool_error(
      "impact",
      json!({ "paths": ["src/users.ts"], "limit": limit }),
    );
    assert!(text.contains("outside 1..=500"), "limit {limit}: {text}");
  }

  let empty = serve.call_tool_error("impact", json!({ "paths": [] }));
  assert!(empty.contains("paths is empty"), "{empty}");

  // The server is still alive after the tool errors.
  let stats = serve.call_tool("stats", json!({}));
  assert!(stats["total_nodes"].is_u64(), "{stats}");

  drop(serve);
  cleanup_work_dir(&work);
}

#[test]
fn serve_context_found_and_empty() {
  let work = isolated_work_dir("serve-context");
  index_into(&work, &impact_context_fixture());

  let mut serve = ServeProcess::spawn(&work);
  serve.initialize();

  let package = serve.call_tool("context", json!({ "text": "who handles POST /api/users" }));
  let status = package["status"].as_str().expect("status");
  assert!(matches!(status, "ok" | "partial"), "{package}");
  let anchors = package["anchors"].as_array().expect("anchors");
  assert!(
    anchors.iter().any(|anchor| anchor == "POST /api/users"),
    "{package}"
  );
  let nodes = package["nodes"].as_array().expect("nodes");
  assert!(
    nodes
      .iter()
      .any(|node| node["id"] == "route:POST /api/users"),
    "{package}"
  );
  assert!(
    package["edges"]
      .as_array()
      .unwrap()
      .iter()
      .any(|edge| edge["kind"] == "HANDLES"),
    "{package}"
  );
  let budget = package["budget"].as_u64().expect("budget echo");
  assert!(nodes.len() as u64 <= budget, "{package}");
  let rendered = serde_json::to_string(&package).unwrap();
  for banned in ["безопасно", "\"snippet\"", "\"source\""] {
    assert!(
      !rendered.contains(banned),
      "banned `{banned}` in {rendered}"
    );
  }

  let prose = serve.call_tool("context", json!({ "text": "почини логин" }));
  assert_eq!(prose["status"], "not_found", "{prose}");
  assert_eq!(prose["anchors"], json!([]), "{prose}");
  assert!(
    !prose["next_step"].as_str().unwrap_or_default().is_empty(),
    "{prose}"
  );

  let unresolved = serve.call_tool("context", json!({ "text": "POST /api/nonexistent" }));
  assert_eq!(unresolved["status"], "not_found", "{unresolved}");
  assert!(
    !unresolved["anchors"]
      .as_array()
      .expect("anchors")
      .is_empty(),
    "{unresolved}"
  );
  let next_step = unresolved["next_step"].as_str().unwrap_or_default();
  assert!(
    next_step.contains("index") || next_step.contains("root"),
    "{unresolved}"
  );

  drop(serve);
  cleanup_work_dir(&work);
}

#[test]
fn serve_context_budget_validation() {
  let work = isolated_work_dir("serve-context-errors");
  index_into(&work, &impact_context_fixture());

  let mut serve = ServeProcess::spawn(&work);
  serve.initialize();

  for budget in [0, 201] {
    let text = serve.call_tool_error("context", json!({ "text": "JWT_SECRET", "budget": budget }));
    assert!(text.contains("outside 1..=200"), "budget {budget}: {text}");
  }

  drop(serve);
  cleanup_work_dir(&work);
}

#[test]
fn serve_impact_context_root_filter() {
  let work_a = isolated_work_dir("serve-root-a");
  let work_b = isolated_work_dir("serve-root-b");
  index_into(&work_a, &impact_context_fixture());
  index_into(&work_b, &repo_root().join("fixtures/data-slice"));

  let config_a = work_a.join(".ctxspan/ctxspan.yaml");
  let config_b = work_b.join(".ctxspan/ctxspan.yaml");
  ctxspan_config::Config::template().write(&config_a).unwrap();
  ctxspan_config::Config::template().write(&config_b).unwrap();

  let root_a = fs::canonicalize(&work_a).unwrap();
  let root_b = fs::canonicalize(&work_b).unwrap();
  let root_a_str = root_a.to_str().unwrap().to_owned();
  let root_b_str = root_b.to_str().unwrap().to_owned();
  let config_a_str = config_a.to_str().unwrap().to_owned();
  let config_b_str = config_b.to_str().unwrap().to_owned();

  let mut serve = ServeProcess::spawn_with(
    &work_a,
    &["--config", &config_a_str, "--config", &config_b_str],
  );
  serve.initialize();

  let in_a = serve.call_tool(
    "impact",
    json!({ "paths": ["src/users.ts"], "root": root_a_str }),
  );
  assert!(
    in_a["summary"]["files_matched"].as_u64().unwrap_or(0) >= 1,
    "{in_a}"
  );
  assert!(affected_has(&in_a, "route:POST /api/users"), "{in_a}");
  assert!(
    in_a["affected"]
      .as_array()
      .unwrap()
      .iter()
      .all(|item| item["node"]["root"] == root_a_str),
    "{in_a}"
  );

  let in_b = serve.call_tool(
    "impact",
    json!({ "paths": ["src/users.ts"], "root": root_b_str }),
  );
  assert_eq!(in_b["summary"]["files_matched"], 0, "{in_b}");
  assert_eq!(in_b["unmatched_files"], json!(["src/users.ts"]), "{in_b}");

  let env_b = serve.call_tool(
    "context",
    json!({ "text": "JWT_SECRET", "root": root_b_str }),
  );
  assert_ne!(env_b["status"], "not_found", "{env_b}");
  assert!(
    env_b["nodes"]
      .as_array()
      .unwrap()
      .iter()
      .any(|node| node["id"] == "env:JWT_SECRET"),
    "{env_b}"
  );

  let env_a = serve.call_tool(
    "context",
    json!({ "text": "JWT_SECRET", "root": root_a_str }),
  );
  assert_eq!(env_a["status"], "not_found", "{env_a}");
  assert!(
    env_a["anchors"]
      .as_array()
      .unwrap()
      .iter()
      .any(|anchor| anchor == "JWT_SECRET"),
    "{env_a}"
  );

  for (tool, arguments) in [
    (
      "impact",
      json!({ "paths": ["src/users.ts"], "root": "no-such-repo" }),
    ),
    (
      "context",
      json!({ "text": "JWT_SECRET", "root": "no-such-repo" }),
    ),
    (
      "explain",
      json!({ "name": "POST /api/users", "root": "no-such-repo" }),
    ),
  ] {
    let text = serve.call_tool_error(tool, arguments);
    assert!(
      text.contains("matches no loaded graph"),
      "{tool} unknown root: {text}"
    );
  }

  drop(serve);
  cleanup_work_dir(&work_a);
  cleanup_work_dir(&work_b);
}

#[test]
fn serve_explain_lists_tool_and_answers() {
  let work = isolated_work_dir("serve-explain");
  index_into(&work, &impact_context_fixture());

  let mut serve = ServeProcess::spawn(&work);
  serve.initialize();

  let tools = serve.list_tools();
  assert!(
    tools.iter().any(|tool| tool["name"] == "explain"),
    "explain tool missing: {tools:?}"
  );

  let route = serve.call_tool("explain", json!({ "name": "POST /api/users" }));
  assert_eq!(route["status"], "ok", "{route}");
  assert!(
    !route["outgoing"].as_array().expect("outgoing").is_empty(),
    "{route}"
  );

  let missing = serve.call_tool("explain", json!({ "name": "missing_probe" }));
  assert_eq!(missing["status"], "not_found", "{missing}");
  assert!(missing["next_step"].is_string(), "{missing}");

  drop(serve);
  cleanup_work_dir(&work);
}

#[test]
fn serve_explain_matches_cli_json_contract() {
  let work = isolated_work_dir("serve-explain-contract");
  index_into(&work, &impact_context_fixture());

  let mut serve = ServeProcess::spawn(&work);
  serve.initialize();
  let mcp = serve.call_tool("explain", json!({ "name": "POST /api/users" }));

  let output = ctxspan_cmd(&work)
    .args(["explain", "POST /api/users", "--json"])
    .output()
    .expect("run CLI explain");
  assert!(
    output.status.success(),
    "CLI explain failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  let cli: Value = serde_json::from_slice(&output.stdout).expect("CLI explain json");

  fn contract_keys(value: &Value) -> std::collections::BTreeSet<String> {
    value
      .as_object()
      .expect("object")
      .keys()
      .filter(|key| !matches!(key.as_str(), "stale" | "stale_reason" | "index_age_seconds"))
      .cloned()
      .collect()
  }

  assert_eq!(contract_keys(&mcp), contract_keys(&cli), "{mcp} vs {cli}");

  let rendered = serde_json::to_string(&mcp).unwrap();
  for banned in ["\"snippet\"", "\"source\"", "\"code\"", "\"body\""] {
    assert!(
      !rendered.contains(banned),
      "banned `{banned}` in {rendered}"
    );
  }

  drop(serve);
  cleanup_work_dir(&work);
}

#[test]
fn serve_workspace_impact_crosses_and_validates_params() {
  let work = isolated_work_dir("serve-workspace");
  let api = work.join("api");
  let worker = work.join("worker");
  copy_dir(&repo_root().join("fixtures/workspace-producer"), &api);
  copy_dir(&repo_root().join("fixtures/workspace-consumer"), &worker);
  for repo in [&api, &worker] {
    ctxspan_cmd(repo)
      .args(["init", "--force"])
      .assert()
      .success();
    ctxspan_cmd(repo).args(["index", "."]).assert().success();
  }
  fs::write(
    work.join("ctxspan.workspace.yaml"),
    "version: 1\nrepos:\n  - name: api\n    root: ./api\n  - name: worker\n    root: ./worker\n    package: \"@acme/worker\"\n",
  )
  .unwrap();
  ctxspan_cmd(&work)
    .args(["workspace", "link"])
    .assert()
    .success();

  let mut serve =
    ServeProcess::spawn_with_serve_args(&work, &["--workspace", "ctxspan.workspace.yaml"]);
  serve.initialize();

  let tools = serve.list_tools();
  let impact_tool = tools
    .iter()
    .find(|tool| tool["name"] == "impact")
    .expect("impact tool");
  let properties = &impact_tool["inputSchema"]["properties"];
  assert!(properties.get("workspace").is_some(), "{impact_tool}");
  assert!(properties.get("repo").is_some(), "{impact_tool}");
  assert!(properties.get("cross_repo").is_some(), "{impact_tool}");

  let cross = serve.call_tool(
    "impact",
    json!({
      "paths": ["src/loop.ts"],
      "workspace": "ctxspan.workspace.yaml",
      "repo": "worker"
    }),
  );
  assert!(cross["affected"]
    .as_array()
    .unwrap()
    .iter()
    .any(|target| target["cross_repo"] == true));
  assert!(cross["workspace"]["cross_repo_targets"].as_u64().unwrap() >= 1);

  let local = serve.call_tool(
    "impact",
    json!({
      "paths": ["src/loop.ts"],
      "repo": "worker",
      "cross_repo": false
    }),
  );
  assert!(local["affected"]
    .as_array()
    .unwrap()
    .iter()
    .all(|target| target.get("cross_repo").is_none()));
  assert_eq!(local["workspace"]["cross_repo_targets"], 0);

  let mismatch = serve.call_tool_error(
    "impact",
    json!({
      "paths": ["src/loop.ts"],
      "repo": "worker",
      "root": api.display().to_string()
    }),
  );
  assert!(mismatch.contains("does not match root"), "{mismatch}");

  let unknown = serve.call_tool_error(
    "impact",
    json!({ "paths": ["src/loop.ts"], "workspace": "missing.yaml" }),
  );
  assert!(unknown.contains("not loaded"), "{unknown}");

  drop(serve);

  let mut single = ServeProcess::spawn(&work.join("api"));
  single.initialize();
  let plain = single.call_tool("impact", json!({ "paths": ["src/publish.ts"] }));
  assert!(plain.get("workspace").is_none(), "{plain}");
  assert!(plain["affected"]
    .as_array()
    .unwrap()
    .iter()
    .all(|target| target.get("cross_repo").is_none()));

  drop(single);
  cleanup_work_dir(&work);
}
