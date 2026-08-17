#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

#[test]
fn golden_fullstack_react() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-fullstack-react");
  let fixture = workspace.join("fixtures/fullstack-slice");
  let golden = workspace.join("fixtures/golden/v0.3-react.json");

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
fn references_fullstack_usercard() {
  let workspace = repo_root();
  let work = isolated_work_dir("references-fullstack-react");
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
    .args(["references", "component:src/UserCard.tsx#UserCard"])
    .assert()
    .success()
    .stdout(predicate::str::contains(
      "component:src/RegisterForm.tsx#RegisterForm",
    ))
    .stdout(predicate::str::contains("RENDERS"))
    .stdout(predicate::str::contains("react-components"));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "UserCard"])
    .assert()
    .success()
    .stdout(predicate::str::contains(
      "component:src/UserCard.tsx#UserCard",
    ));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "RegisterForm"])
    .assert()
    .success()
    .stdout(predicate::str::contains(
      "component:src/RegisterForm.tsx#RegisterForm",
    ));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "createUser"])
    .assert()
    .success()
    .stdout(predicate::str::contains("fn:src/users.ts#createUser"));

  cleanup_work_dir(&work);
}
