#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

#[test]
fn env_usage_data_slice_jwt_secret() {
  let workspace = repo_root();
  let work = isolated_work_dir("env-usage");
  let fixture = workspace.join("fixtures/data-slice");

  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();

  ctxspan_cmd(&work)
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

#[test]
fn env_usage_module_and_class_method() {
  let work = isolated_work_dir("env-usage-module");
  std::fs::create_dir_all(work.join("src")).unwrap();
  std::fs::write(
    work.join("src/logger.ts"),
    "const level = process.env.LOG_LEVEL || 'debug'\nexport { level }\n",
  )
  .unwrap();
  std::fs::write(
    work.join("src/schema.ts"),
    r#"
class Schema {
  public static async handle() {
    return process.env.NODE_ENV === 'production'
  }
}
export default Schema
"#,
  )
  .unwrap();

  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["index"])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["env-usage", "LOG_LEVEL"])
    .assert()
    .success()
    .stdout(predicate::str::contains("mod:src/logger"))
    .stdout(predicate::str::contains("changeme").not())
    .stdout(predicate::str::contains("\"value\"").not());

  ctxspan_cmd(&work)
    .args(["env-usage", "NODE_ENV"])
    .assert()
    .success()
    .stdout(predicate::str::contains("fn:src/schema.ts#Schema.handle"))
    .stdout(predicate::str::contains("\"value\"").not());

  cleanup_work_dir(&work);
}
