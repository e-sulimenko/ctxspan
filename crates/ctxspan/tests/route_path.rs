#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::Path;

use assert_cmd::cargo::cargo_bin_cmd;
use serde_json::Value;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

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

fn init_and_index(work: &Path, fixture: &Path) {
  cargo_bin_cmd!("ctxspan")
    .current_dir(work)
    .args(["init", "--force"])
    .assert()
    .success();

  cargo_bin_cmd!("ctxspan")
    .current_dir(work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();
}

fn cli_json(work: &Path, args: &[&str]) -> Value {
  let output = cargo_bin_cmd!("ctxspan")
    .current_dir(work)
    .args(args)
    .output()
    .expect("run ctxspan");
  assert!(
    output.status.success(),
    "ctxspan {} failed: {}",
    args.join(" "),
    String::from_utf8_lossy(&output.stderr)
  );
  serde_json::from_slice(&output.stdout).unwrap_or_else(|err| {
    panic!(
      "stdout JSON for {}: {err}; stdout={}",
      args.join(" "),
      String::from_utf8_lossy(&output.stdout)
    )
  })
}

#[test]
fn nextjs_fastify_route_keeps_first_path() {
  let workspace = repo_root();
  let work = isolated_work_dir("v06-route-path");
  let root = work.join("combined");
  copy_dir(&workspace.join("fixtures/v0.5-nextjs"), &root);
  copy_dir(&workspace.join("fixtures/v0.5-fastify"), &root);

  init_and_index(&work, &root);

  let found = cli_json(&work, &["find", "GET /api/users"]);
  let matches = found["matches"].as_array().expect("find matches");
  let route = matches
    .iter()
    .find(|m| m["id"] == "route:GET /api/users")
    .unwrap_or_else(|| panic!("find must return route:GET /api/users: {found}"));
  let path = route["path"].as_str().unwrap_or("");
  assert!(
    path.contains("app/api/users/route.ts"),
    "route path must be first writer (nextjs), got {path:?}: {found}"
  );
  assert!(
    !path.contains("app.ts"),
    "route path must not be last writer (fastify), got {path:?}: {found}"
  );

  let refs = cli_json(&work, &["references", "route:GET /api/users"]);
  let handles: Vec<&Value> = refs["references"]
    .as_array()
    .expect("references array")
    .iter()
    .filter(|r| r["edge_kind"] == "HANDLES")
    .collect();
  assert_eq!(
    handles.len(),
    2,
    "expected two HANDLES (nextjs + fastify): {refs}"
  );

  let extractors: Vec<&str> = handles
    .iter()
    .filter_map(|r| r["provenance"]["extractor"].as_str())
    .collect();
  assert!(
    extractors.contains(&"nextjs"),
    "HANDLES must include nextjs: {refs}"
  );
  assert!(
    extractors.contains(&"fastify"),
    "HANDLES must include fastify: {refs}"
  );

  cleanup_work_dir(&work);
}
