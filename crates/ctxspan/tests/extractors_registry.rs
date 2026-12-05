#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::Path;

use serde_json::Value;

use common::{cleanup_work_dir, ctxspan_cmd, ctxspan_cmd_setup, isolated_work_dir, repo_root};

const ALL_NAMES: &[&str] = &[
  "rust-core",
  "axum-routes",
  "sql-migrations",
  "typescript-core",
  "pg-queries",
  "mongodb-queries",
  "env-vars",
  "express-routes",
  "nestjs-routes",
  "graphql",
  "react-components",
  "http-client",
  "sequelize",
  "kafkajs",
  "prisma",
  "typeorm",
  "nextjs",
  "rabbitmq",
  "clickhouse",
  "fastify",
  "redux",
];

fn init_repo(work: &Path) {
  ctxspan_cmd(work)
    .args(["init", "--force"])
    .assert()
    .success();
}

fn write_repo_config(work: &Path, body: &str) {
  fs::create_dir_all(work.join(".ctxspan")).unwrap();
  fs::write(
    work.join(".ctxspan/ctxspan.yaml"),
    format!("version: 1\nroot: ..\nignore: []\n{body}"),
  )
  .unwrap();
}

fn index(work: &Path, fixture: &str, extra: &[&str]) {
  let fixture = repo_root().join(fixture);
  let mut cmd = ctxspan_cmd(work);
  cmd.args(["index", fixture.to_str().unwrap()]);
  cmd.args(extra);
  cmd.assert().success();
}

fn index_dot(work: &Path, extra: &[&str]) {
  let mut cmd = ctxspan_cmd(work);
  cmd.args(["index", "."]);
  cmd.args(extra);
  cmd.assert().success();
}

fn find_total(work: &Path, query: &str) -> u64 {
  let out = ctxspan_cmd(work)
    .args(["find", query])
    .output()
    .expect("run find");
  assert!(
    out.status.success(),
    "find failed: {}",
    String::from_utf8_lossy(&out.stderr)
  );
  let value: Value = serde_json::from_slice(&out.stdout).unwrap();
  value["total"].as_u64().unwrap_or_default()
}

#[test]
fn list_text_lists_all_extractors() {
  let work = isolated_work_dir("extractors-list-text");
  let out = ctxspan_cmd(&work)
    .args(["extractors", "list", "--all"])
    .output()
    .unwrap();
  assert!(out.status.success());
  let text = String::from_utf8(out.stdout).unwrap();
  for name in ALL_NAMES {
    assert!(text.contains(name), "missing {name} in {text}");
  }
  assert!(text.contains("21 of 21 enabled"));
  cleanup_work_dir(&work);
}

#[test]
fn list_json_is_stable() {
  let work = isolated_work_dir("extractors-list-json");
  let out = ctxspan_cmd(&work)
    .args(["extractors", "list", "--json"])
    .output()
    .unwrap();
  assert!(out.status.success());
  let value: Value = serde_json::from_slice(&out.stdout).unwrap();
  assert_eq!(value["schema"], "ctxspan.extractors/1");
  assert_eq!(value["totals"]["available"], 21);
  assert_eq!(value["totals"]["enabled"], 21);
  assert_eq!(value["totals"]["disabled"], 0);
  let rows = value["extractors"].as_array().unwrap();
  assert_eq!(rows.len(), 21);
  let names: Vec<&str> = rows
    .iter()
    .map(|row| row["name"].as_str().unwrap())
    .collect();
  assert_eq!(names, ALL_NAMES);
  let prisma = rows.iter().find(|row| row["name"] == "prisma").unwrap();
  assert_eq!(prisma["order"], 15);
  assert_eq!(prisma["options"][0]["name"], "field_level");
  assert_eq!(prisma["options"][0]["kind"], "bool");
  cleanup_work_dir(&work);
}

#[test]
fn list_works_outside_a_repo() {
  let work = isolated_work_dir("extractors-no-repo");
  let out = ctxspan_cmd(&work)
    .args(["extractors", "list", "--json"])
    .output()
    .unwrap();
  assert!(
    out.status.success(),
    "stderr: {}",
    String::from_utf8_lossy(&out.stderr)
  );
  let value: Value = serde_json::from_slice(&out.stdout).unwrap();
  assert_eq!(value["totals"]["enabled"], 21);
  assert_eq!(value["config"]["files"].as_array().unwrap().len(), 0);
  cleanup_work_dir(&work);
}

#[test]
fn list_previews_cli_flags() {
  let work = isolated_work_dir("extractors-preview");
  let out = ctxspan_cmd(&work)
    .args(["extractors", "list", "--json", "--extractors", "rust-core"])
    .output()
    .unwrap();
  assert!(out.status.success());
  let value: Value = serde_json::from_slice(&out.stdout).unwrap();
  assert_eq!(value["totals"]["enabled"], 1);
  let rows = value["extractors"].as_array().unwrap();
  let enabled: Vec<&str> = rows
    .iter()
    .filter(|row| row["enabled"] == true)
    .map(|row| row["name"].as_str().unwrap())
    .collect();
  assert_eq!(enabled, vec!["rust-core"]);
  let redux = rows.iter().find(|row| row["name"] == "redux").unwrap();
  assert_eq!(redux["source"], "not_in_enable");
  cleanup_work_dir(&work);
}

#[test]
fn config_disable_redux_removes_slices() {
  let work = isolated_work_dir("extractors-disable-redux");
  init_repo(&work);
  write_repo_config(&work, "extractors:\n  disable: [redux]\n");
  index(&work, "fixtures/v0.8-redux", &[]);
  assert_eq!(find_total(&work, "slice:counter"), 0);
  cleanup_work_dir(&work);
}

#[test]
fn default_config_keeps_redux_slices() {
  let work = isolated_work_dir("extractors-default-redux");
  init_repo(&work);
  index(&work, "fixtures/v0.8-redux", &[]);
  assert_eq!(find_total(&work, "slice:counter"), 1);
  cleanup_work_dir(&work);
}

#[test]
fn cli_no_extractor_redux_matches_config() {
  let work = isolated_work_dir("extractors-no-extractor");
  init_repo(&work);
  index(&work, "fixtures/v0.8-redux", &["--no-extractor", "redux"]);
  assert_eq!(find_total(&work, "slice:counter"), 0);
  cleanup_work_dir(&work);
}

#[test]
fn cli_allowlist_limits_graph() {
  let work = isolated_work_dir("extractors-allowlist");
  init_repo(&work);
  index(
    &work,
    "fixtures/fullstack-slice",
    &["--extractors", "rust-core"],
  );
  assert_eq!(find_total(&work, "POST /api/users"), 0);
  assert_eq!(find_total(&work, "process.env"), 0);
  cleanup_work_dir(&work);
}

#[test]
fn unknown_extractor_fails_index_with_hint() {
  let work = isolated_work_dir("extractors-unknown");
  init_repo(&work);
  let fixture = repo_root().join("fixtures/rust-mini");
  ctxspan_cmd(&work)
    .args(["index", fixture.to_str().unwrap(), "--extractors", "redx"])
    .assert()
    .failure()
    .stderr(predicates::str::contains("did you mean `redux`"));
  cleanup_work_dir(&work);
}

#[test]
fn doctor_reports_extractors() {
  let work = isolated_work_dir("extractors-doctor");
  ctxspan_cmd_setup(&work).args(["index"]).assert().success();
  let out = ctxspan_cmd_setup(&work)
    .args(["doctor", "--json"])
    .output()
    .unwrap();
  let value: Value = serde_json::from_slice(&out.stdout).unwrap();
  let check = value["checks"]
    .as_array()
    .unwrap()
    .iter()
    .find(|check| check["id"] == "extractors")
    .expect("extractors check");
  assert_eq!(check["status"], "info");
  assert!(check["summary"].as_str().unwrap().contains("21 of 21"));
  cleanup_work_dir(&work);
}

#[test]
fn doctor_flags_bad_config() {
  let work = isolated_work_dir("extractors-doctor-bad");
  ctxspan_cmd_setup(&work).args(["index"]).assert().success();
  write_repo_config(&work, "extractors:\n  disble: [redux]\n");
  let out = ctxspan_cmd_setup(&work)
    .args(["doctor", "--json"])
    .output()
    .unwrap();
  assert_eq!(out.status.code(), Some(1));
  let value: Value = serde_json::from_slice(&out.stdout).unwrap();
  let check = value["checks"]
    .as_array()
    .unwrap()
    .iter()
    .find(|check| check["id"] == "extractors")
    .expect("extractors check");
  assert_eq!(check["status"], "error");
  let path = check["path"].as_str().unwrap();
  assert!(
    path.contains(".ctxspan/ctxspan.yaml"),
    "doctor must name the effective repo config, got {path}"
  );
  cleanup_work_dir(&work);
}

#[test]
fn cli_allowlist_order_does_not_change_graph() {
  let first = isolated_work_dir("extractors-order-a");
  let second = isolated_work_dir("extractors-order-b");
  init_repo(&first);
  init_repo(&second);
  index(
    &first,
    "fixtures/v0.8-redux",
    &["--extractors", "typescript-core,redux"],
  );
  index(
    &second,
    "fixtures/v0.8-redux",
    &["--extractors", "redux,typescript-core"],
  );

  let stats = |work: &Path| -> Value {
    let out = ctxspan_cmd(work).args(["stats"]).output().unwrap();
    assert!(out.status.success());
    serde_json::from_slice(&out.stdout).unwrap()
  };
  let a = stats(&first);
  let b = stats(&second);
  assert_eq!(a["total_nodes"], b["total_nodes"], "{a} vs {b}");
  assert_eq!(a["total_edges"], b["total_edges"], "{a} vs {b}");
  assert_eq!(a["nodes"], b["nodes"], "{a} vs {b}");
  assert_eq!(a["edges"], b["edges"], "{a} vs {b}");
  cleanup_work_dir(&first);
  cleanup_work_dir(&second);
}

#[test]
fn duplicate_cli_names_dedupe_in_totals() {
  let work = isolated_work_dir("extractors-dupes");
  let out = ctxspan_cmd(&work)
    .args([
      "extractors",
      "list",
      "--json",
      "--extractors",
      "rust-core,rust-core",
    ])
    .output()
    .unwrap();
  assert!(out.status.success());
  let value: Value = serde_json::from_slice(&out.stdout).unwrap();
  assert_eq!(value["totals"]["enabled"], 1);
  assert_eq!(value["totals"]["disabled"], 20);
  let enabled: Vec<&str> = value["extractors"]
    .as_array()
    .unwrap()
    .iter()
    .filter(|row| row["enabled"] == true)
    .map(|row| row["name"].as_str().unwrap())
    .collect();
  assert_eq!(enabled, vec!["rust-core"]);
  cleanup_work_dir(&work);
}

#[test]
fn list_all_keeps_registry_order_for_reordered_allowlist() {
  let work = isolated_work_dir("extractors-all-order");
  let out = ctxspan_cmd(&work)
    .args([
      "extractors",
      "list",
      "--json",
      "--all",
      "--extractors",
      "redux,typescript-core",
    ])
    .output()
    .unwrap();
  assert!(out.status.success());
  let value: Value = serde_json::from_slice(&out.stdout).unwrap();
  let rows = value["extractors"].as_array().unwrap();
  let names: Vec<&str> = rows
    .iter()
    .map(|row| row["name"].as_str().unwrap())
    .collect();
  assert_eq!(names, ALL_NAMES);
  let enabled: Vec<&str> = rows
    .iter()
    .filter(|row| row["enabled"] == true)
    .map(|row| row["name"].as_str().unwrap())
    .collect();
  assert_eq!(enabled, vec!["typescript-core", "redux"]);
  cleanup_work_dir(&work);
}

#[test]
fn extractors_and_no_extractor_conflict() {
  let work = isolated_work_dir("extractors-conflict");
  ctxspan_cmd(&work)
    .args([
      "extractors",
      "list",
      "--extractors",
      "rust-core",
      "--no-extractor",
      "redux",
    ])
    .assert()
    .failure()
    .code(2)
    .stderr(predicates::str::contains("cannot be used with"));
  cleanup_work_dir(&work);
}

#[test]
fn disable_is_loud_in_list() {
  let work = isolated_work_dir("extractors-loud");
  init_repo(&work);
  write_repo_config(&work, "extractors:\n  disable: [redux]\n");
  let out = ctxspan_cmd(&work)
    .args(["extractors", "list"])
    .output()
    .unwrap();
  assert!(out.status.success());
  let text = String::from_utf8(out.stdout).unwrap();
  assert!(text.contains("20 of 21 enabled"), "{text}");
  assert!(text.contains("redux"), "{text}");
  assert!(text.contains("disabled in"), "{text}");
  assert!(text.contains(".ctxspan/ctxspan.yaml"), "{text}");
  cleanup_work_dir(&work);
}

fn copy_dir(src: &Path, dst: &Path) {
  fs::create_dir_all(dst).unwrap();
  for entry in fs::read_dir(src).unwrap() {
    let entry = entry.unwrap();
    let name = entry.file_name();
    if name == ".ctxspan" || name == "node_modules" {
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

fn prisma_field_edges(work: &Path) -> Vec<String> {
  let out = ctxspan_cmd(work)
    .args(["references", "fn:src/users.prisma.ts#listEmails"])
    .output()
    .unwrap();
  assert!(
    out.status.success(),
    "references failed: {}",
    String::from_utf8_lossy(&out.stderr)
  );
  let value: Value = serde_json::from_slice(&out.stdout).unwrap();
  value["references"]
    .as_array()
    .unwrap()
    .iter()
    .filter(|edge| {
      edge["provenance"]["extractor"] == "prisma"
        && edge["id"]
          .as_str()
          .is_some_and(|id| id.starts_with("column:"))
    })
    .map(|edge| edge["id"].as_str().unwrap().to_owned())
    .collect()
}

#[test]
fn config_prisma_field_level_false_removes_column_edges() {
  let work = isolated_work_dir("extractors-field-level");
  copy_dir(&repo_root().join("fixtures/v0.10-field"), &work);
  init_repo(&work);

  index_dot(&work, &[]);
  assert!(
    !prisma_field_edges(&work).is_empty(),
    "default field_level=true must emit column READS"
  );

  write_repo_config(
    &work,
    "extractors:\n  options:\n    prisma:\n      field_level: false\n",
  );
  index_dot(&work, &["--force"]);
  assert!(
    prisma_field_edges(&work).is_empty(),
    "field_level=false must keep table-level edges only"
  );

  cleanup_work_dir(&work);
}
