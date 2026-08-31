#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use assert_cmd::cargo::cargo_bin_cmd;
use common::{cleanup_work_dir, ctxspan_cmd_home, isolated_work_dir, spawn_ctxspan_home};

fn write(path: &Path, content: &str) {
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent).unwrap();
  }
  fs::write(path, content).unwrap();
}

const CARGO_TOML: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

fn find_ids(json: &Value) -> Vec<String> {
  json["matches"]
    .as_array()
    .unwrap_or(&vec![])
    .iter()
    .filter_map(|m| m["id"].as_str().map(str::to_owned))
    .collect()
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
  fn spawn(work: &Path, home: &Path) -> Self {
    let mut child = spawn_ctxspan_home(work, home)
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
fn init_does_not_write_repo_yaml_and_serve_from_subdir_sees_own_graph() {
  let base = isolated_work_dir("v07-home");
  let home = base.join("home");
  let repo_a = base.join("alpha");
  let repo_b = base.join("beta");
  fs::create_dir_all(&repo_a).unwrap();
  fs::create_dir_all(&repo_b).unwrap();
  write(&repo_a.join("Cargo.toml"), CARGO_TOML);
  write(&repo_b.join("Cargo.toml"), CARGO_TOML);
  write(&repo_a.join("src/lib.rs"), "pub fn alpha_fn() {}\n");
  write(&repo_b.join("src/lib.rs"), "pub fn beta_fn() {}\n");

  ctxspan_cmd_home(&repo_a, &home)
    .arg("init")
    .assert()
    .success();
  ctxspan_cmd_home(&repo_b, &home)
    .arg("init")
    .assert()
    .success();

  assert!(!repo_a.join(".ctxspan/ctxspan.yaml").exists());
  assert!(repo_a.join(".ctxspan").is_dir());
  let home_yaml = home.join("ctxspan.yaml");
  assert!(home_yaml.is_file());
  let yaml = fs::read_to_string(&home_yaml).unwrap();
  assert!(!yaml.contains("languages"));
  assert!(!yaml.contains("root:"));

  ctxspan_cmd_home(&repo_a, &home)
    .arg("index")
    .assert()
    .success();
  ctxspan_cmd_home(&repo_b, &home)
    .arg("index")
    .assert()
    .success();

  let nested = repo_a.join("src");
  let out_a = ctxspan_cmd_home(&nested, &home)
    .args(["find", "alpha_fn"])
    .assert()
    .success()
    .get_output()
    .stdout
    .clone();
  let json_a: Value = serde_json::from_slice(&out_a).unwrap();
  assert!(
    find_ids(&json_a).iter().any(|id| id.contains("alpha_fn")),
    "expected alpha_fn in {json_a}"
  );

  let out_b = ctxspan_cmd_home(&nested, &home)
    .args(["find", "beta_fn"])
    .assert()
    .success()
    .get_output()
    .stdout
    .clone();
  let json_b: Value = serde_json::from_slice(&out_b).unwrap();
  assert!(
    find_ids(&json_b)
      .iter()
      .all(|id| !id.contains("beta_fn")),
    "subdir of A must not see B: {json_b}"
  );

  let mut serve = ServeProcess::spawn(&nested, &home);
  serve.initialize();
  let mcp_a = serve.call_tool("find", json!({ "name": "alpha_fn" }));
  assert!(
    find_ids(&mcp_a).iter().any(|id| id.contains("alpha_fn")),
    "serve from subdir of A must see alpha_fn: {mcp_a}"
  );
  let mcp_b = serve.call_tool("find", json!({ "name": "beta_fn" }));
  assert!(
    find_ids(&mcp_b)
      .iter()
      .all(|id| !id.contains("beta_fn")),
    "serve from subdir of A must not see B: {mcp_b}"
  );
  drop(serve);

  cleanup_work_dir(&base);
}

#[test]
fn index_under_home_does_not_scan_home_yaml_as_repo() {
  let user_home = isolated_work_dir("v07-unix-home");
  let repo = user_home.join("proj");
  fs::create_dir_all(&repo).unwrap();
  write(&repo.join("Cargo.toml"), CARGO_TOML);
  write(&repo.join("src/lib.rs"), "pub fn only_in_proj() {}\n");

  let mut init = cargo_bin_cmd!("ctxspan");
  init
    .current_dir(&repo)
    .env("HOME", &user_home)
    .env_remove("CTXSPAN_HOME")
    .arg("init")
    .assert()
    .success();

  assert!(user_home.join(".ctxspan/ctxspan.yaml").is_file());
  assert!(!repo.join(".ctxspan/ctxspan.yaml").exists());

  let mut index = cargo_bin_cmd!("ctxspan");
  index
    .current_dir(&repo)
    .env("HOME", &user_home)
    .env_remove("CTXSPAN_HOME")
    .arg("index")
    .assert()
    .success();

  let mut find = cargo_bin_cmd!("ctxspan");
  let out = find
    .current_dir(&repo)
    .env("HOME", &user_home)
    .env_remove("CTXSPAN_HOME")
    .args(["find", "only_in_proj"])
    .assert()
    .success()
    .get_output()
    .stdout
    .clone();
  let json: Value = serde_json::from_slice(&out).unwrap();
  assert!(
    find_ids(&json)
      .iter()
      .any(|id| id.contains("only_in_proj")),
    "index must stay in repo, not $HOME: {json}"
  );

  cleanup_work_dir(&user_home);
}
