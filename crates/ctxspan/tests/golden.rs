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
fn golden_rust_mini() {
  let root = repo_root();
  let fixture = root.join("fixtures/rust-mini");
  let golden = root.join("fixtures/golden/v0.1-rust.json");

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
    .args(["check", golden.to_str().unwrap()])
    .assert()
    .success()
    .stdout(predicate::str::contains("OK"));
}
