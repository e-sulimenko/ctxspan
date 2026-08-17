#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

#[test]
fn blast_radius_data_slice() {
  let workspace = repo_root();
  let work = isolated_work_dir("blast-radius");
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
    .args(["blast-radius", "column:public.users.user_id"])
    .assert()
    .success()
    .stdout(predicate::str::contains("fn:src/db/users.ts#createUser"))
    .stdout(predicate::str::contains("fn:src/db/getUser.ts#getUser"))
    .stdout(predicate::str::contains("fn:data_slice::create_user"))
    .stdout(predicate::str::contains("route:POST /api/users"))
    .stdout(predicate::str::contains("possibly_affected:"))
    .stdout(predicate::str::contains("\"extractor\""))
    .stdout(predicate::str::contains("pg-queries"))
    .stdout(predicate::str::contains("safe").not())
    .stdout(predicate::str::contains("безопасно").not());

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["blast-radius", "fn:data_slice::create_user"])
    .assert()
    .success()
    .stdout(predicate::str::contains("route:POST /api/users"));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["blast-radius", "collection:users"])
    .assert()
    .success()
    .stdout(predicate::str::contains("fn:src/db/mongo.ts#findUser"));

  cleanup_work_dir(&work);
}
