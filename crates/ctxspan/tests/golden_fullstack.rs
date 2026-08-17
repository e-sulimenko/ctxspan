#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

#[test]
fn golden_fullstack() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-fullstack");
  let fixture = workspace.join("fixtures/fullstack-slice");
  let golden = workspace.join("fixtures/golden/v0.3-fullstack.json");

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
    .args(["check", golden.to_str().unwrap()])
    .assert()
    .success()
    .stdout(predicate::str::contains("OK"));

  cleanup_work_dir(&work);
}

#[test]
fn blast_radius_fullstack_column_to_ui() {
  let workspace = repo_root();
  let work = isolated_work_dir("blast-radius-fullstack");
  let fixture = workspace.join("fixtures/fullstack-slice");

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
    .args(["blast-radius", "column:public.users.user_id"])
    .assert()
    .success()
    .stdout(predicate::str::contains(
      "component:src/RegisterForm.tsx#RegisterForm",
    ))
    .stdout(predicate::str::contains("route:POST /api/users"))
    .stdout(predicate::str::contains("gql:Query.users"))
    .stdout(predicate::str::contains("http-client"))
    .stdout(predicate::str::contains("express-routes"))
    .stdout(predicate::str::contains("graphql"))
    .stdout(predicate::str::contains("pg-queries"))
    .stdout(predicate::str::contains("safe").not())
    .stdout(predicate::str::contains("безопасно").not());

  cleanup_work_dir(&work);
}
