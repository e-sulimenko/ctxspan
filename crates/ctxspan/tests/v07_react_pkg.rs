#[path = "common/mod.rs"]
mod common;

use predicates::prelude::*;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

#[test]
fn package_import_does_not_unique_name_renders() {
  let workspace = repo_root();
  let work = isolated_work_dir("v07-react-pkg");
  let fixture = workspace.join("fixtures/v0.7-react-pkg");

  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();

  ctxspan_cmd(&work)
    .args(["references", "component:apps/vite/root.tsx#ErrorBoundary"])
    .assert()
    .success()
    .stdout(predicate::str::contains("Layout").not());

  ctxspan_cmd(&work)
    .args(["references", "component:src/UserCard.tsx#UserCard"])
    .assert()
    .success()
    .stdout(predicate::str::contains(
      "component:src/App.tsx#App",
    ))
    .stdout(predicate::str::contains("RENDERS"));

  cleanup_work_dir(&work);
}
