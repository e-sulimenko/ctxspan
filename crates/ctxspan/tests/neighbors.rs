use std::path::PathBuf;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

fn repo_root() -> PathBuf {
  PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    .join("../..")
    .canonicalize()
    .expect("resolve repo root")
}

#[test]
fn neighbors_rust_mini_create_user() {
  let root = repo_root();
  let fixture = root.join("fixtures/rust-mini");

  cargo_bin_cmd!("ctxspan")
    .current_dir(&root)
    .args(["init", "--force"])
    .assert()
    .success();

  cargo_bin_cmd!("ctxspan")
    .current_dir(&root)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();

  cargo_bin_cmd!("ctxspan")
    .current_dir(&root)
    .args(["neighbors", "create_user", "--depth", "2"])
    .assert()
    .success()
    .stdout(predicate::str::contains("fn:rust_mini::checkout"))
    .stdout(predicate::str::contains("fn:rust_mini::save_user"));
}
