#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

#[test]
fn env_usage_data_slice_jwt_secret() {
  let workspace = repo_root();
  let work = isolated_work_dir("env-usage");
  let fixture = workspace.join("fixtures/data-slice");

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
    .args(["env-usage", "JWT_SECRET"])
    .assert()
    .success()
    .stdout(predicate::str::contains(
      "fn:src/config/auth.ts#verifyToken",
    ))
    .stdout(predicate::str::contains("file:.env.example"))
    .stdout(predicate::str::contains("changeme").not())
    .stdout(predicate::str::contains("\"value\"").not());

  cleanup_work_dir(&work);
}
