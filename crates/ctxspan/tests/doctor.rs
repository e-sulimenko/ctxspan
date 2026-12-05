#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use common::{
  cleanup_work_dir, ctxspan_cmd_setup, installed_ctxspan_cmd, isolated_work_dir, setup_path,
};

fn app(work: &std::path::Path) {
  fs::write(
    work.join("app.ts"),
    "export function ping() { return 1 }\nexport function pong() { return ping() }\n",
  )
  .unwrap();
}

fn run_index(work: &std::path::Path) {
  ctxspan_cmd_setup(work).args(["index"]).assert().success();
}

fn run_setup_cursor(work: &std::path::Path) {
  ctxspan_cmd_setup(work)
    .args(["setup", "--host", "cursor"])
    .assert()
    .success();
}

fn json(stdout: &[u8]) -> Value {
  serde_json::from_slice(stdout).expect("doctor --json must print JSON")
}

fn host<'a>(report: &'a Value, id: &str, scope: &str) -> &'a Value {
  report["hosts"]
    .as_array()
    .unwrap()
    .iter()
    .find(|host| host["id"] == id && host["scope"] == scope)
    .unwrap_or_else(|| panic!("no host {id} {scope} in {}", report["hosts"]))
}

#[test]
fn doctor_without_a_graph_points_at_index_and_exits_1() {
  let work = isolated_work_dir("doctor-empty");
  app(&work);
  ctxspan_cmd_setup(&work)
    .args(["doctor"])
    .assert()
    .failure()
    .stdout(predicates::str::contains("ctxspan index"));
  cleanup_work_dir(&work);
}

#[test]
fn doctor_on_an_indexed_repo_is_ok_and_json_is_stable() {
  let work = isolated_work_dir("doctor-ok");
  app(&work);
  run_index(&work);
  run_setup_cursor(&work);

  installed_ctxspan_cmd(&work)
    .args(["doctor", "--json"])
    .assert()
    .success();
  let out = installed_ctxspan_cmd(&work)
    .args(["doctor", "--json"])
    .output()
    .unwrap();
  assert!(
    out.status.success(),
    "stderr: {}",
    String::from_utf8_lossy(&out.stderr)
  );
  let report = json(&out.stdout);
  assert_eq!(report["schema"], "ctxspan.doctor/1");
  assert_eq!(report["status"], "ok");
  assert!(report["graph"]["nodes"].as_u64().unwrap() > 0);
  assert!(report["coverage"]["total_holes"].is_u64());
  assert!(report["checks"]
    .as_array()
    .unwrap()
    .iter()
    .any(|check| check["id"] == "binary" && check["status"] == "ok"));

  installed_ctxspan_cmd(&work)
    .args(["doctor"])
    .assert()
    .success()
    .stdout(predicates::str::contains("nodes"));
  cleanup_work_dir(&work);
}

#[test]
fn doctor_reports_a_broken_host_config() {
  let work = isolated_work_dir("doctor-broken");
  app(&work);
  run_index(&work);
  run_setup_cursor(&work);
  let path = work.join("home/.cursor/mcp.json");
  fs::write(&path, "{\"mcpServers\": ").unwrap();

  let out = installed_ctxspan_cmd(&work)
    .args(["doctor", "--json"])
    .output()
    .unwrap();
  assert_eq!(out.status.code(), Some(1));
  let report = json(&out.stdout);
  assert_eq!(host(&report, "cursor", "global")["state"], "broken");
  assert_eq!(report["status"], "error");
  cleanup_work_dir(&work);
}

#[test]
fn doctor_marks_a_stale_index_as_warn() {
  let work = isolated_work_dir("doctor-stale");
  app(&work);
  run_index(&work);
  run_setup_cursor(&work);
  let now = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .unwrap()
    .as_secs();

  let out = installed_ctxspan_cmd(&work)
    .env("CTXSPAN_NOW", (now + 7200).to_string())
    .args(["doctor", "--json"])
    .output()
    .unwrap();
  assert_eq!(out.status.code(), Some(2));
  let report = json(&out.stdout);
  assert_eq!(report["status"], "warn");
  let next = report["next"].as_array().unwrap();
  assert!(next.iter().any(|item| item == "ctxspan index"), "{next:?}");
  cleanup_work_dir(&work);
}

#[test]
fn doctor_with_an_installed_binary_and_empty_home_suggests_setup() {
  let work = isolated_work_dir("doctor-empty-home");
  app(&work);
  run_index(&work);
  ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "claude"])
    .assert()
    .success();

  let out = installed_ctxspan_cmd(&work)
    .args(["doctor", "--json"])
    .output()
    .unwrap();
  assert_eq!(out.status.code(), Some(2));
  let report = json(&out.stdout);
  assert_eq!(report["status"], "warn");
  let next = report["next"].as_array().unwrap();
  assert!(next.iter().any(|item| item == "ctxspan setup"), "{next:?}");
  let hosts = report["hosts"].as_array().unwrap();
  assert!(hosts.iter().any(|host| host["state"] == "not_installed"));
  let env = report["checks"]
    .as_array()
    .unwrap()
    .iter()
    .find(|check| check["id"] == "env")
    .expect("env check");
  let summary = env["summary"].as_str().unwrap();
  assert!(summary.contains("CTXSPAN_SETUP_SKIP_PATH"), "{summary}");
  assert!(!summary.contains('='), "env values leaked: {summary}");
  cleanup_work_dir(&work);
}

#[test]
fn doctor_rejects_config() {
  let work = isolated_work_dir("doctor-config");
  app(&work);
  run_index(&work);
  ctxspan_cmd_setup(&work)
    .args(["--config", "x.yaml", "doctor"])
    .assert()
    .failure()
    .stderr(predicates::str::contains("does not support --config"));
  cleanup_work_dir(&work);
}

#[test]
fn doctor_flags_an_entry_that_points_at_a_missing_binary() {
  let work = isolated_work_dir("doctor-stale-command");
  app(&work);
  run_index(&work);
  run_setup_cursor(&work);
  let path = work.join("home/.cursor/mcp.json");
  fs::write(
    &path,
    "{\"mcpServers\":{\"ctxspan\":{\"command\":\"/nonexistent/ctxspan\",\"args\":[\"serve\"]}}}\n",
  )
  .unwrap();

  let out = installed_ctxspan_cmd(&work)
    .env("PATH", setup_path(&work))
    .args(["doctor", "--json"])
    .output()
    .unwrap();
  assert_eq!(out.status.code(), Some(2));
  let report = json(&out.stdout);
  assert_eq!(host(&report, "cursor", "global")["state"], "stale_command");
  cleanup_work_dir(&work);
}
