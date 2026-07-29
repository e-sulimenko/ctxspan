use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

fn temp_repo() -> PathBuf {
  let path = std::env::temp_dir().join(format!(
    "ctxspan-serve-test-{}-{}",
    std::process::id(),
    SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap()
      .as_nanos()
  ));
  fs::create_dir_all(&path).expect("create temp repo");
  path
}

#[test]
fn serve_fails_without_graph_db() {
  let repo = temp_repo();

  cargo_bin_cmd!("ctxspan")
    .current_dir(&repo)
    .arg("init")
    .assert()
    .success();

  cargo_bin_cmd!("ctxspan")
    .current_dir(&repo)
    .arg("serve")
    .assert()
    .failure()
    .stderr(predicate::str::contains("graph database not found"));

  let _ = fs::remove_dir_all(repo);
}
