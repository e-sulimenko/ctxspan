#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

/// Clean regression: isolated `.ctxspan` per fixture, no shared workspace graph.db.
#[test]
fn regression_golden_v01_and_v02_sql() {
  let workspace = repo_root();
  let golden_v01 = workspace.join("fixtures/golden/v0.1-rust.json");
  let golden_v02 = workspace.join("fixtures/golden/v0.2-sql-migrations.json");
  let rust_mini = workspace.join("fixtures/rust-mini");
  let data_slice = workspace.join("fixtures/data-slice");

  let work_rust = isolated_work_dir("regression-v01");
  cargo_bin_cmd!("ctxspan")
    .current_dir(&work_rust)
    .args(["init", "--force"])
    .assert()
    .success();
  cargo_bin_cmd!("ctxspan")
    .current_dir(&work_rust)
    .args(["index", rust_mini.to_str().unwrap()])
    .assert()
    .success()
    .stdout(predicate::str::contains("Indexed 3 files"));
  cargo_bin_cmd!("ctxspan")
    .current_dir(&work_rust)
    .args(["check", golden_v01.to_str().unwrap()])
    .assert()
    .success()
    .stdout(predicate::str::contains("OK"));
  cleanup_work_dir(&work_rust);

  let work_sql = isolated_work_dir("regression-v02-sql");
  cargo_bin_cmd!("ctxspan")
    .current_dir(&work_sql)
    .args(["init", "--force"])
    .assert()
    .success();
  cargo_bin_cmd!("ctxspan")
    .current_dir(&work_sql)
    .args(["index", data_slice.to_str().unwrap()])
    .assert()
    .success()
    .stdout(predicate::str::contains("Indexed 3 files"));
  cargo_bin_cmd!("ctxspan")
    .current_dir(&work_sql)
    .args(["check", golden_v02.to_str().unwrap()])
    .assert()
    .success()
    .stdout(predicate::str::contains("OK"));
  cleanup_work_dir(&work_sql);
}
