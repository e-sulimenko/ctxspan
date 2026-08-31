#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

#[test]
fn incremental_second_index_skips_files() {
  let workspace = repo_root();
  let work = isolated_work_dir("incremental-skip");
  let fixture = workspace.join("fixtures/rust-mini");
  let golden = workspace.join("fixtures/golden/v0.1-rust.json");

  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success()
    .stdout(predicate::str::contains("skipped"))
    .stdout(predicate::str::contains("Indexed 0 files"));

  ctxspan_cmd(&work)
    .args(["check", golden.to_str().unwrap()])
    .assert()
    .success()
    .stdout(predicate::str::contains("OK"));

  cleanup_work_dir(&work);
}

#[test]
fn force_rebuilds_graph() {
  let workspace = repo_root();
  let work = isolated_work_dir("incremental-force");
  let fixture = workspace.join("fixtures/rust-mini");
  let golden = workspace.join("fixtures/golden/v0.1-rust.json");

  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["index", "--force", fixture.to_str().unwrap()])
    .assert()
    .success()
    .stdout(predicate::str::contains("skipped 0"));

  ctxspan_cmd(&work)
    .args(["check", golden.to_str().unwrap()])
    .assert()
    .success()
    .stdout(predicate::str::contains("OK"));

  cleanup_work_dir(&work);
}
