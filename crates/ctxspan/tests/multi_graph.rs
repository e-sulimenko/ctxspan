#[path = "common/mod.rs"]
mod common;

use std::fs;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

fn init_and_index(work: &std::path::Path, fixture: &std::path::Path) {
  ctxspan_cmd(work)
    .args(["init", "--force"])
    .assert()
    .success();

  ctxspan_cmd(work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();

  // `--config` still uses fixture-layout yaml next to graph.db
  let yaml = work.join(".ctxspan/ctxspan.yaml");
  ctxspan_config::Config::template().write(&yaml).unwrap();
}

#[test]
fn multi_config_stats_find_and_index_rejects_two() {
  let workspace = repo_root();
  let work_a = isolated_work_dir("multi-a");
  let work_b = isolated_work_dir("multi-b");
  let rust_mini = workspace.join("fixtures/rust-mini");
  let data_slice = workspace.join("fixtures/data-slice");

  init_and_index(&work_a, &rust_mini);
  init_and_index(&work_b, &data_slice);

  let config_a = work_a.join(".ctxspan/ctxspan.yaml");
  let config_b = work_b.join(".ctxspan/ctxspan.yaml");
  let root_a = fs::canonicalize(&work_a).unwrap();
  let root_b = fs::canonicalize(&work_b).unwrap();

  cargo_bin_cmd!("ctxspan")
    .args([
      "--config",
      config_a.to_str().unwrap(),
      "--config",
      config_b.to_str().unwrap(),
      "stats",
    ])
    .assert()
    .success()
    .stdout(predicate::str::contains("\"graphs\""))
    .stdout(predicate::str::contains(root_a.to_str().unwrap()))
    .stdout(predicate::str::contains(root_b.to_str().unwrap()));

  cargo_bin_cmd!("ctxspan")
    .args([
      "--config",
      config_a.to_str().unwrap(),
      "--config",
      config_b.to_str().unwrap(),
      "find",
      "entry",
    ])
    .assert()
    .success()
    .stdout(predicate::str::contains("fn:rust_mini::entry"));

  cargo_bin_cmd!("ctxspan")
    .args([
      "--config",
      config_a.to_str().unwrap(),
      "--config",
      config_b.to_str().unwrap(),
      "shared",
      "JWT_SECRET",
    ])
    .assert()
    .success()
    .stdout(predicate::str::contains("env:JWT_SECRET"))
    .stdout(predicate::str::contains("\"matched\":false"));

  cargo_bin_cmd!("ctxspan")
    .args(["--config", config_b.to_str().unwrap(), "boundaries", "pg"])
    .assert()
    .success()
    .stdout(predicate::str::contains("pkg:pg"))
    .stdout(predicate::str::contains("mod:src/db/users"));

  cargo_bin_cmd!("ctxspan")
    .args([
      "--config",
      config_a.to_str().unwrap(),
      "--config",
      config_b.to_str().unwrap(),
      "index",
    ])
    .assert()
    .failure()
    .stderr(predicate::str::contains("one --config"));

  cleanup_work_dir(&work_a);
  cleanup_work_dir(&work_b);
}
