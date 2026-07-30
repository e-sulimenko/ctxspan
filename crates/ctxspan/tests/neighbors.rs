#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

#[test]
fn neighbors_rust_mini_create_user() {
  let workspace = repo_root();
  let work = isolated_work_dir("neighbors");
  let fixture = workspace.join("fixtures/rust-mini");

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["init", "--force"])
    .assert()
    .success();

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["neighbors", "create_user", "--depth", "2"])
    .assert()
    .success()
    .stdout(predicate::str::contains("fn:rust_mini::checkout"))
    .stdout(predicate::str::contains("fn:rust_mini::save_user"));

  cleanup_work_dir(&work);
}
