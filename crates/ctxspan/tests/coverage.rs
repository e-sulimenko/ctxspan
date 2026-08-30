#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use serde_json::Value;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

fn init_and_index(work: &std::path::Path, fixture: &std::path::Path) {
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

fn coverage_json(work: &std::path::Path) -> Value {
  let output = cargo_bin_cmd!("ctxspan")
    .current_dir(work)
    .arg("coverage")
    .output()
    .expect("run ctxspan coverage");
  assert!(
    output.status.success(),
    "coverage failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  serde_json::from_slice(&output.stdout).expect("coverage stdout JSON")
}

fn hole_ids(json: &Value) -> Vec<String> {
  json["holes"]
    .as_array()
    .expect("holes array")
    .iter()
    .filter_map(|h| h["id"].as_str().map(str::to_owned))
    .collect()
}

#[test]
fn coverage_reports_orphans_table_and_unresolved_gql() {
  let workspace = repo_root();
  let work = isolated_work_dir("coverage-holes");
  let fixture = workspace.join("fixtures/v0.6-coverage");

  init_and_index(&work, &fixture);
  let json = coverage_json(&work);

  let table_holes = json["summary"]["table_without_reads_writes"]
    .as_u64()
    .expect("table_without_reads_writes");
  assert!(table_holes >= 1, "expected unused orphans table: {json}");

  let ids = hole_ids(&json);
  assert!(
    ids.iter().any(|id| id == "table:public.orphans"),
    "holes must include table:public.orphans: {json}"
  );
  let orphan = json["holes"]
    .as_array()
    .unwrap()
    .iter()
    .find(|h| h["id"] == "table:public.orphans")
    .unwrap();
  assert_eq!(orphan["kind"], "table");
  assert_eq!(orphan["missing"], "READS|WRITES");

  let gql_holes = json["summary"]["gql_without_resolves"]
    .as_u64()
    .expect("gql_without_resolves");
  assert!(
    gql_holes >= 1,
    "schema Query.uncovered should be a gql hole: {json}"
  );
  assert!(
    ids.iter().any(|id| id == "gql:Query.uncovered"),
    "gql hole must be gql:Query.uncovered: {json}"
  );
  let gql = json["holes"]
    .as_array()
    .unwrap()
    .iter()
    .find(|h| h["id"] == "gql:Query.uncovered")
    .unwrap();
  assert_eq!(gql["missing"], "RESOLVES");

  cleanup_work_dir(&work);
}

#[test]
fn coverage_data_slice_users_is_not_a_hole() {
  let workspace = repo_root();
  let work = isolated_work_dir("coverage-data-slice");
  let fixture = workspace.join("fixtures/data-slice");

  init_and_index(&work, &fixture);
  let json = coverage_json(&work);
  let ids = hole_ids(&json);
  assert!(
    !ids.iter().any(|id| id == "table:public.users"),
    "used table:public.users must not be a hole: {json}"
  );

  cleanup_work_dir(&work);
}
