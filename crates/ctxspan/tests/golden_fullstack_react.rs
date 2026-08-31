#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

#[test]
fn golden_fullstack_react() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-fullstack-react");
  let fixture = workspace.join("fixtures/fullstack-slice");
  let golden = workspace.join("fixtures/golden/v0.3-react.json");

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
fn references_fullstack_usercard() {
  let workspace = repo_root();
  let work = isolated_work_dir("references-fullstack-react");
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
    .args(["references", "component:src/UserCard.tsx#UserCard"])
    .assert()
    .success()
    .stdout(predicate::str::contains(
      "component:src/RegisterForm.tsx#RegisterForm",
    ))
    .stdout(predicate::str::contains("RENDERS"))
    .stdout(predicate::str::contains("react-components"));

  ctxspan_cmd(&work)
    .args(["find", "UserCard"])
    .assert()
    .success()
    .stdout(predicate::str::contains(
      "component:src/UserCard.tsx#UserCard",
    ));

  ctxspan_cmd(&work)
    .args(["find", "RegisterForm"])
    .assert()
    .success()
    .stdout(predicate::str::contains(
      "component:src/RegisterForm.tsx#RegisterForm",
    ));

  ctxspan_cmd(&work)
    .args(["find", "createUser"])
    .assert()
    .success()
    .stdout(predicate::str::contains("fn:src/users.ts#createUser"));

  cleanup_work_dir(&work);
}
