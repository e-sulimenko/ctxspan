#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

#[test]
fn golden_fullstack_http() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-fullstack-http");
  let fixture = workspace.join("fixtures/fullstack-slice");
  let golden = workspace.join("fixtures/golden/v0.3-http.json");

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

#[test]
fn callees_fullstack_register_form() {
  let workspace = repo_root();
  let work = isolated_work_dir("callees-fullstack-http");
  let fixture = workspace.join("fixtures/fullstack-slice");

  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["callees", "component:src/RegisterForm.tsx#RegisterForm"])
    .assert()
    .success()
    .stdout(predicate::str::contains("route:POST /api/users"));

  ctxspan_cmd(&work)
    .args(["references", "component:src/RegisterForm.tsx#RegisterForm"])
    .assert()
    .success()
    .stdout(predicate::str::contains("route:POST /api/users"))
    .stdout(predicate::str::contains("CALLS"))
    .stdout(predicate::str::contains("http-client"));

  cleanup_work_dir(&work);
}
