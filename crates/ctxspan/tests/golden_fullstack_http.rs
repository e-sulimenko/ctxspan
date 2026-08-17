#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

#[test]
fn golden_fullstack_http() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-fullstack-http");
  let fixture = workspace.join("fixtures/fullstack-slice");
  let golden = workspace.join("fixtures/golden/v0.3-http.json");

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
fn callees_fullstack_register_form() {
  let workspace = repo_root();
  let work = isolated_work_dir("callees-fullstack-http");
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
    .args(["callees", "component:src/RegisterForm.tsx#RegisterForm"])
    .assert()
    .success()
    .stdout(predicate::str::contains("route:POST /api/users"));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["references", "component:src/RegisterForm.tsx#RegisterForm"])
    .assert()
    .success()
    .stdout(predicate::str::contains("route:POST /api/users"))
    .stdout(predicate::str::contains("CALLS"))
    .stdout(predicate::str::contains("http-client"));

  cleanup_work_dir(&work);
}
