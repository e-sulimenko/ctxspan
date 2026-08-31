#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

#[test]
fn neighbors_rust_mini_create_user() {
  let workspace = repo_root();
  let work = isolated_work_dir("neighbors");
  let fixture = workspace.join("fixtures/rust-mini");

  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["neighbors", "create_user", "--depth", "2"])
    .assert()
    .success()
    .stdout(predicate::str::contains("fn:rust_mini::checkout"))
    .stdout(predicate::str::contains("fn:rust_mini::save_user"));

  cleanup_work_dir(&work);
}
