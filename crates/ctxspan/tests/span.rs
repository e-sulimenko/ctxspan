#[path = "common/mod.rs"]
mod common;

use predicates::prelude::*;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

#[test]
fn span_data_slice_package_or_empty() {
  let workspace = repo_root();
  let work = isolated_work_dir("span");
  let fixture = workspace.join("fixtures/data-slice");

  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["span", "--text", "JWT_SECRET", "--budget", "0"])
    .assert()
    .failure()
    .stderr(predicate::str::contains("budget"));

  ctxspan_cmd(&work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["span", "--text", "почини логин"])
    .assert()
    .success()
    .stdout("");

  ctxspan_cmd(&work)
    .args(["span", "--text", "rotate JWT_SECRET"])
    .assert()
    .success()
    .stdout(predicate::str::contains("env:JWT_SECRET"))
    .stdout(predicate::str::contains(
      "fn:src/config/auth.ts#verifyToken",
    ))
    .stdout(predicate::str::contains("file:.env.example"))
    .stdout(predicate::str::contains("changeme").not())
    .stdout(predicate::str::contains("Static analysis only"));

  ctxspan_cmd(&work)
    .args(["span", "who handles POST /api/users"])
    .assert()
    .success()
    .stdout(predicate::str::contains("route:POST /api/users"))
    .stdout(predicate::str::contains("fn:data_slice::create_user"))
    .stdout(predicate::str::contains("column:public.users.user_id"))
    .stdout(predicate::str::contains("HANDLES"));

  ctxspan_cmd(&work)
    .args(["span", "--text", "см. src/main.rs"])
    .assert()
    .success()
    .stdout(predicate::str::contains("src/main.rs"));

  ctxspan_cmd(&work)
    .args(["span", "--text", "JWT_SECRET", "--budget", "1"])
    .assert()
    .success()
    .stdout(predicate::str::contains("\"partial\":true"))
    .stdout(predicate::str::contains("env:JWT_SECRET"));

  cleanup_work_dir(&work);
}
