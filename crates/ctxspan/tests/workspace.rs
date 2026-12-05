#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use predicates::prelude::*;
use serde_json::Value;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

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

struct Fixture {
  work: PathBuf,
  api: PathBuf,
  worker: PathBuf,
  workspace: PathBuf,
}

fn setup(prefix: &str) -> Fixture {
  let work = isolated_work_dir(prefix);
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
  let workspace = work.join("ctxspan.workspace.yaml");
  fs::write(
    &workspace,
    "version: 1\nrepos:\n  - name: api\n    root: ./api\n  - name: worker\n    root: ./worker\n    package: \"@acme/worker\"\n",
  )
  .unwrap();
  Fixture {
    work,
    api,
    worker,
    workspace,
  }
}

fn link(work: &Path) -> Value {
  let output = ctxspan_cmd(work)
    .args(["workspace", "link", "--json"])
    .output()
    .expect("workspace link");
  assert!(
    output.status.success(),
    "workspace link failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  serde_json::from_slice(&output.stdout).expect("workspace link json")
}

fn impact(work: &Path, args: &[&str]) -> Value {
  let output = ctxspan_cmd(work)
    .arg("impact")
    .args(args)
    .arg("--format")
    .arg("json")
    .output()
    .expect("impact");
  assert!(
    output.status.success(),
    "impact failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  serde_json::from_slice(&output.stdout).expect("impact json")
}

fn link_by_id<'a>(artifact: &'a Value, id: &str) -> Option<&'a Value> {
  artifact["links"]
    .as_array()
    .unwrap()
    .iter()
    .find(|link| link["id"] == id)
}

fn affected<'a>(response: &'a Value, id: &str) -> Option<&'a Value> {
  response["affected"]
    .as_array()
    .unwrap()
    .iter()
    .find(|target| target["node"]["id"] == id)
}

#[test]
fn workspace_link_two_repos() {
  let fixture = setup("ws-link");
  let artifact = link(&fixture.work);

  let topic = link_by_id(&artifact, "topic:user.created").expect("topic link");
  assert!((topic["confidence"].as_f64().unwrap() - 0.9).abs() < 1e-6);
  let env = link_by_id(&artifact, "env:USER_REGION").expect("env link");
  assert!((env["confidence"].as_f64().unwrap() - 0.6).abs() < 1e-6);
  let http = link_by_id(&artifact, "http:POST /api/users").expect("http link");
  assert!((http["confidence"].as_f64().unwrap() - 0.7).abs() < 1e-6);
  let data = link_by_id(&artifact, "table:app.users").expect("data link");
  assert!((data["confidence"].as_f64().unwrap() - 0.6).abs() < 1e-6);
  let package = link_by_id(&artifact, "pkg:@acme/worker").expect("package link");
  assert!((package["confidence"].as_f64().unwrap() - 0.85).abs() < 1e-6);

  let ignored = artifact["ignored"].as_array().unwrap();
  assert!(ignored.iter().any(|item| item["id"] == "env:PORT"));
  assert!(ignored
    .iter()
    .any(|item| item["id"] == "table:public.users"));
  assert!(ignored.iter().any(|item| item["id"] == "http:GET /health"));
  assert!(!artifact["links"]
    .as_array()
    .unwrap()
    .iter()
    .any(|link| link["id"] == "http:GET /health"));

  cleanup_work_dir(&fixture.work);
}

#[test]
fn impact_workspace_crosses_topic() {
  let fixture = setup("ws-cross");
  link(&fixture.work);

  let response = impact(
    &fixture.work,
    &[
      "--workspace",
      "ctxspan.workspace.yaml",
      "--repo",
      "api",
      "--files",
      "src/publish.ts",
    ],
  );
  let handle = affected(&response, "fn:src/worker.ts#run")
    .or_else(|| affected(&response, "fn:src/loop.ts#run"))
    .or_else(|| affected(&response, "fn:src/worker.ts#handleUser"))
    .expect("consumer handler");
  assert_eq!(handle["cross_repo"], true);
  assert_eq!(handle["node"]["root"], fixture.worker.display().to_string());
  assert_eq!(handle["link_kind"], "topic");
  assert!(handle["via_links"]
    .as_array()
    .unwrap()
    .iter()
    .any(|link| link["id"] == "topic:user.created"));
  assert_eq!(response["workspace"]["cross_repo"], true);
  assert!(response["workspace"]["links_used"].as_u64().unwrap() >= 1);

  // Same change without a workspace: byte-for-byte old contract, no cross fields.
  let local = impact(&fixture.api, &["--files", "src/publish.ts"]);
  assert!(local.get("workspace").is_none());
  assert!(local["affected"]
    .as_array()
    .unwrap()
    .iter()
    .all(|target| target.get("cross_repo").is_none()));

  cleanup_work_dir(&fixture.work);
}

#[test]
fn impact_workspace_http_client_is_terminal() {
  let fixture = setup("ws-http");
  link(&fixture.work);

  let response = impact(
    &fixture.work,
    &[
      "--workspace",
      "ctxspan.workspace.yaml",
      "--repo",
      "worker",
      "--files",
      "src/client.ts",
    ],
  );
  let route = affected(&response, "route:POST /api/users").expect("server route");
  assert_eq!(route["cross_repo"], true);
  assert_eq!(route["link_kind"], "http");
  assert_eq!(route["node"]["root"], fixture.api.display().to_string());

  let response = impact(
    &fixture.work,
    &[
      "--workspace",
      "ctxspan.workspace.yaml",
      "--repo",
      "api",
      "--files",
      "src/server.ts",
    ],
  );
  let http_call = affected(&response, "http_call:POST /api/users").expect("client http_call");
  assert_eq!(http_call["cross_repo"], true);
  assert_eq!(
    http_call["node"]["root"],
    fixture.worker.display().to_string()
  );
  assert!(affected(&response, "fn:src/client.ts#callUsers").is_some());

  cleanup_work_dir(&fixture.work);
}

#[test]
fn impact_workspace_cycle_and_caps() {
  let fixture = setup("ws-cycle");
  link(&fixture.work);

  let response = impact(
    &fixture.work,
    &[
      "--workspace",
      "ctxspan.workspace.yaml",
      "--repo",
      "worker",
      "--files",
      "src/loop.ts",
    ],
  );
  assert!(
    response["workspace"]["cycles_cut"].as_u64().unwrap() >= 1,
    "cycle must be cut: {response}"
  );
  let mut seen = std::collections::HashSet::new();
  for target in response["affected"].as_array().unwrap() {
    let key = (
      target["node"]["root"].as_str().unwrap_or("").to_owned(),
      target["node"]["id"].as_str().unwrap().to_owned(),
    );
    assert!(seen.insert(key), "duplicate (root,id) in {response}");
  }

  let limited = impact(
    &fixture.work,
    &[
      "--workspace",
      "ctxspan.workspace.yaml",
      "--repo",
      "worker",
      "--files",
      "src/loop.ts",
      "--limit",
      "1",
    ],
  );
  assert!(limited["summary"]["omitted_by_limit"].as_u64().unwrap() > 0);
  assert_eq!(limited["summary"]["partial"], true);
  assert_eq!(limited["affected"].as_array().unwrap().len(), 1);

  cleanup_work_dir(&fixture.work);
}

#[test]
fn workspace_stale_and_no_refresh() {
  let fixture = setup("ws-stale");
  link(&fixture.work);

  let file = fixture.worker.join("src/worker.ts");
  let mut source = fs::read_to_string(&file).unwrap();
  source.push_str("\n// touched after the workspace link\n");
  fs::write(&file, source).unwrap();
  std::thread::sleep(std::time::Duration::from_millis(1100));
  ctxspan_cmd(&fixture.worker)
    .args(["index", "."])
    .assert()
    .success();

  let stale = impact(
    &fixture.work,
    &[
      "--workspace",
      "ctxspan.workspace.yaml",
      "--repo",
      "worker",
      "--files",
      "src/loop.ts",
      "--no-refresh",
    ],
  );
  assert_eq!(stale["workspace"]["stale"], true);
  assert_eq!(stale["workspace"]["source"], "artifact");
  assert_eq!(stale["summary"]["partial"], true);
  assert!(stale["workspace"]["stale_reason"]
    .as_str()
    .unwrap()
    .contains("indexed_at"));

  let live = impact(
    &fixture.work,
    &[
      "--workspace",
      "ctxspan.workspace.yaml",
      "--repo",
      "worker",
      "--files",
      "src/loop.ts",
    ],
  );
  assert_eq!(live["workspace"]["source"], "live");

  ctxspan_cmd(&fixture.work)
    .args(["workspace", "link"])
    .assert()
    .success();
  let fresh = impact(
    &fixture.work,
    &[
      "--workspace",
      "ctxspan.workspace.yaml",
      "--repo",
      "worker",
      "--files",
      "src/loop.ts",
      "--no-refresh",
    ],
  );
  assert_eq!(fresh["workspace"]["stale"], false);

  cleanup_work_dir(&fixture.work);
}

#[test]
fn workspace_remove_suppresses_auto_link() {
  let fixture = setup("ws-remove");
  link(&fixture.work);

  ctxspan_cmd(&fixture.work)
    .args([
      "workspace",
      "remove",
      "--kind",
      "env",
      "--id",
      "env:USER_REGION",
    ])
    .assert()
    .success();

  let yaml = fs::read_to_string(&fixture.workspace).unwrap();
  assert!(yaml.contains("suppress"));
  assert!(yaml.contains("env:USER_REGION"));

  let artifact = link(&fixture.work);
  assert!(link_by_id(&artifact, "env:USER_REGION").is_none());
  assert!(link_by_id(&artifact, "topic:user.created").is_some());

  cleanup_work_dir(&fixture.work);
}

#[test]
fn impact_workspace_package_importer_reaches_provider_repo() {
  let fixture = setup("ws-package");
  link(&fixture.work);

  // `src/server.ts` imports `@acme/worker`, declared as worker's package.
  let response = impact(
    &fixture.work,
    &[
      "--workspace",
      "ctxspan.workspace.yaml",
      "--repo",
      "api",
      "--files",
      "src/server.ts",
    ],
  );
  let repo = affected(&response, "repo:worker").expect("package target");
  assert_eq!(repo["cross_repo"], true);
  assert_eq!(repo["node"]["kind"], "repo");
  assert_eq!(repo["node"]["root"], fixture.worker.display().to_string());
  assert_eq!(repo["link_kind"], "package");
  assert!((repo["link_confidence"].as_f64().unwrap() - 0.85).abs() < 1e-6);
  assert!(repo["via_links"]
    .as_array()
    .unwrap()
    .iter()
    .any(|link| link["id"] == "pkg:@acme/worker"));
  // The module that imports `@acme/worker` is itself a seed for this file, so
  // the link fires from `mod:src/server`; the pkg node is the alternative path.
  assert!(repo["via"]
    .as_array()
    .unwrap()
    .iter()
    .any(|id| { id == "pkg:@acme/worker" || id == "mod:src/server" }));
  // The provider repo is a terminal signal: no worker files are expanded.
  assert!(response["affected"]
    .as_array()
    .unwrap()
    .iter()
    .filter(|target| target["node"]["root"] == fixture.worker.display().to_string())
    .all(|target| target["link_kind"] != "package" || target["node"]["kind"] == "repo"));
  assert!(response["workspace"]["links_used"].as_u64().unwrap() >= 1);

  cleanup_work_dir(&fixture.work);
}

#[test]
fn impact_workspace_package_without_provider_is_unlinked() {
  let fixture = setup("ws-package-neg");
  fs::write(
    &fixture.workspace,
    "version: 1\nrepos:\n  - name: api\n    root: ./api\n  - name: worker\n    root: ./worker\n",
  )
  .unwrap();
  let artifact = link(&fixture.work);
  assert!(link_by_id(&artifact, "pkg:@acme/worker").is_none());
  assert!(artifact["ignored"]
    .as_array()
    .unwrap()
    .iter()
    .any(|item| item["id"] == "pkg:@acme/worker" && item["reason"] == "no_provider"));

  let response = impact(
    &fixture.work,
    &[
      "--workspace",
      "ctxspan.workspace.yaml",
      "--repo",
      "api",
      "--files",
      "src/server.ts",
    ],
  );
  assert!(affected(&response, "repo:worker").is_none());
  assert!(response["unlinked"]
    .as_array()
    .unwrap()
    .iter()
    .any(|item| item["kind"] == "pkg" && item["reason_kind"] == "link_no_provider"));

  cleanup_work_dir(&fixture.work);
}

#[test]
fn workspace_remove_http_by_node_id_drops_link() {
  let fixture = setup("ws-remove-http");
  link(&fixture.work);

  ctxspan_cmd(&fixture.work)
    .args([
      "workspace",
      "remove",
      "--kind",
      "http",
      "--id",
      "route:POST /api/users",
    ])
    .assert()
    .success()
    .stdout(predicate::str::contains("suppressed http:POST /api/users"))
    .stdout(predicate::str::contains("no longer linked"));

  let yaml = fs::read_to_string(&fixture.workspace).unwrap();
  assert!(yaml.contains("http:POST /api/users"));
  assert!(!yaml.contains("route:POST /api/users"));

  let listed = ctxspan_cmd(&fixture.work)
    .args(["workspace", "list", "--json"])
    .output()
    .expect("workspace list");
  assert!(listed.status.success());
  let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
  assert!(link_by_id(&listed, "http:POST /api/users").is_none());
  assert!(link_by_id(&listed, "topic:user.created").is_some());

  ctxspan_cmd(&fixture.work)
    .args(["workspace", "validate"])
    .assert()
    .success();

  let artifact = link(&fixture.work);
  assert!(link_by_id(&artifact, "http:POST /api/users").is_none());

  cleanup_work_dir(&fixture.work);
}

#[test]
fn workspace_link_exits_two_on_warnings() {
  let fixture = setup("ws-exit");
  ctxspan_cmd(&fixture.work)
    .args(["workspace", "link"])
    .assert()
    .success();

  // A second server route for the same METHOD path makes the http link
  // ambiguous: warning + no link + exit 2 for `link` and `validate`.
  fs::write(
    fixture.worker.join("src/also-server.ts"),
    "const express = require('express');\nconst app = express();\napp.post('/api/users', (req, res) => res.json({ ok: true }));\nmodule.exports = { app };\n",
  )
  .unwrap();
  ctxspan_cmd(&fixture.worker)
    .args(["index", "."])
    .assert()
    .success();

  let output = ctxspan_cmd(&fixture.work)
    .args(["workspace", "link", "--json"])
    .output()
    .expect("workspace link");
  assert_eq!(output.status.code(), Some(2));
  let artifact: Value = serde_json::from_slice(&output.stdout).unwrap();
  assert!(artifact["warnings"]
    .as_array()
    .unwrap()
    .iter()
    .any(|warning| warning["reason"]
      .as_str()
      .unwrap()
      .starts_with("ambiguous_server")));

  ctxspan_cmd(&fixture.work)
    .args(["workspace", "validate"])
    .assert()
    .code(2);

  cleanup_work_dir(&fixture.work);
}

#[test]
fn workspace_invalid_artifact_is_reported_as_live() {
  let fixture = setup("ws-invalid");
  link(&fixture.work);

  let artifact_path = fixture.work.join(".ctxspan/workspace.json");
  assert!(artifact_path.is_file());
  fs::write(&artifact_path, "{ not json").unwrap();

  let response = impact(
    &fixture.work,
    &[
      "--workspace",
      "ctxspan.workspace.yaml",
      "--repo",
      "api",
      "--files",
      "src/publish.ts",
      "--no-refresh",
    ],
  );
  assert_eq!(response["workspace"]["source"], "live");
  assert_eq!(response["workspace"]["stale"], true);
  assert!(response["workspace"]["warnings"]
    .as_array()
    .unwrap()
    .iter()
    .any(|warning| warning.as_str().unwrap().contains("rebuilt live")));

  cleanup_work_dir(&fixture.work);
}

#[test]
fn workspace_ambiguous_repo_requires_repo_flag() {
  let fixture = setup("ws-ambiguous");
  fs::write(
    fixture.api.join("src/client.ts"),
    "export function apiSide() { return 1; }\n",
  )
  .unwrap();
  ctxspan_cmd(&fixture.api)
    .args(["index", "."])
    .assert()
    .success();
  link(&fixture.work);

  let ambiguous = impact(
    &fixture.api,
    &[
      "--workspace",
      "../ctxspan.workspace.yaml",
      "--files",
      "src/client.ts",
    ],
  );
  assert!(ambiguous["ambiguous_repo_files"]
    .as_array()
    .unwrap()
    .iter()
    .any(|item| item == "src/client.ts"));
  assert!(ambiguous["changed"].as_array().unwrap().is_empty());
  assert_eq!(ambiguous["summary"]["partial"], true);
  assert!(ambiguous["next_step"]
    .as_str()
    .unwrap_or_default()
    .contains("--repo"));

  let chosen = impact(
    &fixture.api,
    &[
      "--workspace",
      "../ctxspan.workspace.yaml",
      "--repo",
      "api",
      "--files",
      "src/client.ts",
    ],
  );
  assert!(!chosen["changed"].as_array().unwrap().is_empty());

  cleanup_work_dir(&fixture.work);
}

#[test]
fn workspace_validate_reports_missing_and_ok() {
  let fixture = setup("ws-validate");
  link(&fixture.work);

  ctxspan_cmd(&fixture.work)
    .args(["workspace", "validate"])
    .assert()
    .success()
    .stdout(predicate::str::contains("ok"));

  fs::remove_file(fixture.worker.join(".ctxspan/graph.db")).unwrap();
  ctxspan_cmd(&fixture.work)
    .args(["workspace", "validate", "--json"])
    .assert()
    .failure()
    .code(1)
    .stdout(predicate::str::contains("error"));

  cleanup_work_dir(&fixture.work);
}

#[test]
fn workspace_init_and_list() {
  let work = isolated_work_dir("ws-init");
  let api = work.join("api");
  fs::create_dir_all(&api).unwrap();
  ctxspan_cmd(&work)
    .args(["workspace", "init", "--repo", "api=./api"])
    .assert()
    .success()
    .stdout(predicate::str::contains("ctxspan.workspace.yaml"));
  let yaml = fs::read_to_string(work.join("ctxspan.workspace.yaml")).unwrap();
  assert!(yaml.contains("name: api"));
  cleanup_work_dir(&work);
}

#[test]
fn workspace_links_match_normalized_golden() {
  let fixture = setup("ws-golden");
  let artifact = link(&fixture.work);

  let mut links = Vec::new();
  for link in artifact["links"].as_array().unwrap() {
    let mut roles_map = serde_json::Map::new();
    for endpoint in link["endpoints"].as_array().unwrap() {
      let roles = endpoint["roles"].as_array().cloned().unwrap_or_default();
      roles_map.insert(
        endpoint["repo"].as_str().unwrap().to_owned(),
        serde_json::Value::Array(roles),
      );
    }
    let confidence = (link["confidence"].as_f64().unwrap() * 100.0).round() / 100.0;
    links.push(serde_json::json!({
      "kind": link["kind"],
      "id": link["id"],
      "confidence": confidence,
      "roles": roles_map,
    }));
  }
  let mut ignored = Vec::new();
  for item in artifact["ignored"].as_array().unwrap() {
    ignored.push(serde_json::json!({
      "kind": item["kind"],
      "id": item["id"],
      "reason": item["reason"],
    }));
  }
  let actual = serde_json::json!({
    "version": 1,
    "description": "Normalized workspace artifact: repo roots become names, timestamps/hashes/evidence are dropped",
    "links": links,
    "ignored": ignored,
    "warnings": artifact["warnings"],
  });
  let golden: Value = serde_json::from_str(
    &fs::read_to_string(repo_root().join("fixtures/golden/v0.11-workspace-links.json")).unwrap(),
  )
  .unwrap();
  assert_eq!(actual, golden);

  cleanup_work_dir(&fixture.work);
}
