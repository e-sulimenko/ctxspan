#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

#[test]
fn route_to_data_data_slice_post_users() {
  let workspace = repo_root();
  let work = isolated_work_dir("route-to-data");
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
    .args(["route-to-data", "POST /api/users"])
    .assert()
    .success()
    .stdout(predicate::str::contains("fn:data_slice::create_user"))
    .stdout(predicate::str::contains("route:POST /api/users"))
    .stdout(predicate::str::contains("column:public.users.user_id"))
    .stdout(predicate::str::contains("\"extractor\""))
    .stdout(predicate::str::contains("axum-routes"));

  cleanup_work_dir(&work);
}

#[test]
fn route_to_data_fullstack_express_post_users() {
  let workspace = repo_root();
  let work = isolated_work_dir("route-to-data-express");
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
    .args(["route-to-data", "POST /api/users"])
    .assert()
    .success()
    .stdout(predicate::str::contains("fn:src/users.ts#createUser"))
    .stdout(predicate::str::contains("route:POST /api/users"))
    .stdout(predicate::str::contains("column:public.users.user_id"))
    .stdout(predicate::str::contains(
      "component:src/RegisterForm.tsx#RegisterForm",
    ))
    .stdout(predicate::str::contains("\"extractor\""))
    .stdout(predicate::str::contains("express-routes"));

  cleanup_work_dir(&work);
}

#[test]
fn route_to_data_fullstack_nestjs_post_users() {
  let workspace = repo_root();
  let work = isolated_work_dir("route-to-data-nestjs");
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
    .args(["route-to-data", "POST /users"])
    .assert()
    .success()
    .stdout(predicate::str::contains(
      "fn:src/users.controller.ts#UsersController.create",
    ))
    .stdout(predicate::str::contains("route:POST /users"))
    .stdout(predicate::str::contains("column:public.users.user_id"))
    .stdout(predicate::str::contains("\"extractor\""))
    .stdout(predicate::str::contains("nestjs-routes"));

  cleanup_work_dir(&work);
}

#[test]
fn route_to_data_fullstack_graphql_query_users() {
  let workspace = repo_root();
  let work = isolated_work_dir("route-to-data-graphql");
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
    .args(["route-to-data", "gql:Query.users"])
    .assert()
    .success()
    .stdout(predicate::str::contains(
      "fn:src/users.resolver.ts#UsersResolver.users",
    ))
    .stdout(predicate::str::contains("gql:Query.users"))
    .stdout(predicate::str::contains("column:public.users.user_id"))
    .stdout(predicate::str::contains("\"extractor\""))
    .stdout(predicate::str::contains("graphql"));

  cleanup_work_dir(&work);
}
