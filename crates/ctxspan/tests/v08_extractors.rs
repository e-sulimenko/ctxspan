#[path = "common/mod.rs"]
mod common;

use predicates::prelude::*;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

#[test]
fn golden_v08_clickhouse_rs() {
  run_check(
    "v08-ch-rs",
    "fixtures/v0.8-clickhouse-rs",
    "fixtures/golden/v0.8-clickhouse-rs.json",
  );
}

#[test]
fn golden_v08_redux() {
  run_check(
    "v08-redux",
    "fixtures/v0.8-redux",
    "fixtures/golden/v0.8-redux.json",
  );
}

#[test]
fn golden_v08_apollo_gql_file() {
  run_check(
    "v08-gql-file",
    "fixtures/v0.8-apollo-gql-file",
    "fixtures/golden/v0.8-apollo-gql-file.json",
  );
}

fn run_check(prefix: &str, fixture: &str, golden: &str) {
  let workspace = repo_root();
  let work = isolated_work_dir(prefix);
  let fixture = workspace.join(fixture);
  let golden = workspace.join(golden);

  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["check", golden.to_str().unwrap()])
    .assert()
    .success()
    .stdout(predicate::str::contains("OK"));

  cleanup_work_dir(&work);
}
