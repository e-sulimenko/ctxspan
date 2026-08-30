#[path = "common/mod.rs"]
mod common;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use serde_json::Value;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

#[test]
fn golden_rust_mini() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-rust-mini");
  let fixture = workspace.join("fixtures/rust-mini");
  let golden = workspace.join("fixtures/golden/v0.1-rust.json");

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

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["stats"])
    .assert()
    .success()
    .stdout(predicate::str::contains("\"indexed_at\":"))
    .stdout(predicate::str::contains("\"index_age_seconds\":"))
    .stdout(predicate::str::contains("\"serve_started_at\":"))
    .stdout(predicate::str::contains("\"memory_loaded_at\":"));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["callers", "b"])
    .assert()
    .success()
    .stdout(predicate::str::contains("\"confidence\":"))
    .stdout(predicate::str::contains("fn:rust_mini::a"));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "S.m"])
    .assert()
    .success()
    .stdout(predicate::str::contains("\"fn_role\":\"method\""));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "entry"])
    .assert()
    .success()
    .stdout(predicate::str::contains("\"fn_role\":\"free\""));

  cleanup_work_dir(&work);
}

#[test]
fn golden_v04_orm_kafka() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-v04");
  let fixture = workspace.join("fixtures/v0.4-slice");
  let golden = workspace.join("fixtures/golden/v0.4-orm-kafka.json");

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

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "user.created"])
    .assert()
    .success()
    .stdout(predicate::str::contains("topic:user.created"));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "conversations"])
    .assert()
    .success()
    .stdout(predicate::str::contains("table:public.conversations"));

  cleanup_work_dir(&work);
}

#[test]
fn golden_v05_prisma() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-v05");
  let fixture = workspace.join("fixtures/v0.5-prisma");
  let golden = workspace.join("fixtures/golden/v0.5-prisma.json");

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

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "users"])
    .assert()
    .success()
    .stdout(predicate::str::contains("table:public.users"));

  cleanup_work_dir(&work);
}

#[test]
fn golden_v05_typeorm() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-v05-typeorm");
  let fixture = workspace.join("fixtures/v0.5-typeorm");
  let golden = workspace.join("fixtures/golden/v0.5-typeorm.json");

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

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "users"])
    .assert()
    .success()
    .stdout(predicate::str::contains("table:public.users"));

  cleanup_work_dir(&work);
}

#[test]
fn golden_v05_nextjs() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-v05-nextjs");
  let fixture = workspace.join("fixtures/v0.5-nextjs");
  let golden = workspace.join("fixtures/golden/v0.5-nextjs.json");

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

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "GET /api/users"])
    .assert()
    .success()
    .stdout(predicate::str::contains("route:GET /api/users"));

  cleanup_work_dir(&work);
}

#[test]
fn golden_v05_rabbitmq() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-v05-rabbitmq");
  let fixture = workspace.join("fixtures/v0.5-rabbitmq");
  let golden = workspace.join("fixtures/golden/v0.5-rabbitmq.json");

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

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "email.send"])
    .assert()
    .success()
    .stdout(predicate::str::contains("queue:email.send"));

  cleanup_work_dir(&work);
}

#[test]
fn golden_v05_clickhouse() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-v05-clickhouse");
  let fixture = workspace.join("fixtures/v0.5-clickhouse");
  let golden = workspace.join("fixtures/golden/v0.5-clickhouse.json");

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

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "events"])
    .assert()
    .success()
    .stdout(predicate::str::contains("ch_table:analytics.events"));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "extra"])
    .assert()
    .success()
    .stdout(predicate::str::contains("ch_table:analytics.extra"));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["blast-radius", "ch_table:analytics.events"])
    .assert()
    .success()
    .stdout(predicate::str::contains("insertEvent"))
    .stdout(predicate::str::contains("listViaMember"));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["blast-radius", "ch_table:analytics.extra"])
    .assert()
    .success()
    .stdout(predicate::str::contains("ch_table:analytics.extra"));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "users"])
    .assert()
    .success()
    .stdout(predicate::str::contains("ch_table:").not());

  cleanup_work_dir(&work);
}

#[test]
fn golden_v05_fastify() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-v05-fastify");
  let fixture = workspace.join("fixtures/v0.5-fastify");
  let golden = workspace.join("fixtures/golden/v0.5-fastify.json");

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

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "GET /api/users"])
    .assert()
    .success()
    .stdout(predicate::str::contains("route:GET /api/users"));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["route-to-data", "GET /api/users"])
    .assert()
    .success()
    .stdout(predicate::str::contains("listUsers"));

  cleanup_work_dir(&work);
}

#[test]
fn golden_v06_mongo() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-v06-mongo");
  let fixture = workspace.join("fixtures/v0.6-mongo");
  let golden = workspace.join("fixtures/golden/v0.6-mongo.json");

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

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["blast-radius", "collection:orders"])
    .assert()
    .success()
    .stdout(predicate::str::contains("createOrder"));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["blast-radius", "collection:users"])
    .assert()
    .success()
    .stdout(predicate::str::contains("listUsers"))
    .stdout(predicate::str::contains("findUserNative"));

  let coverage = cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .arg("coverage")
    .output()
    .expect("coverage");
  assert!(
    coverage.status.success(),
    "coverage failed: {}",
    String::from_utf8_lossy(&coverage.stderr)
  );
  let coverage_json: Value =
    serde_json::from_slice(&coverage.stdout).expect("coverage stdout JSON");
  let hole_ids: Vec<String> = coverage_json["holes"]
    .as_array()
    .expect("holes array")
    .iter()
    .filter_map(|h| h["id"].as_str().map(str::to_owned))
    .collect();
  assert!(
    !hole_ids.iter().any(|id| id == "collection:users"),
    "used collection:users must not be a coverage hole: {coverage_json}"
  );
  assert!(
    !hole_ids.iter().any(|id| id == "collection:orders"),
    "used collection:orders must not be a coverage hole: {coverage_json}"
  );

  cleanup_work_dir(&work);
}

#[test]
fn golden_v06_apollo() {
  let workspace = repo_root();
  let work = isolated_work_dir("golden-v06-apollo");
  let fixture = workspace.join("fixtures/v0.6-apollo");
  let golden = workspace.join("fixtures/golden/v0.6-apollo.json");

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

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["callees", "component:src/UsersPage.tsx#UsersPage"])
    .assert()
    .success()
    .stdout(predicate::str::contains("gql:Query.users"));

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["route-to-data", "gql:Query.users"])
    .assert()
    .success()
    .stdout(predicate::str::contains("UsersPage"))
    .stdout(predicate::str::contains("gql:Query.users"));

  let find_missing = cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["find", "gql:Query.missing"])
    .output()
    .expect("find gql:Query.missing");
  assert!(
    find_missing.status.success(),
    "find failed: {}",
    String::from_utf8_lossy(&find_missing.stderr)
  );
  let find_json: Value = serde_json::from_slice(&find_missing.stdout).expect("find stdout JSON");
  let match_ids: Vec<String> = find_json["matches"]
    .as_array()
    .expect("matches array")
    .iter()
    .filter_map(|m| m["id"].as_str().map(str::to_owned))
    .collect();
  assert!(
    !match_ids.iter().any(|id| id == "gql:Query.missing"),
    "MissingDocument must not seed gql:Query.missing: {find_json}"
  );

  let callees_missing = cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .args(["callees", "component:src/MissingPage.tsx#MissingPage"])
    .output()
    .expect("callees MissingPage");
  assert!(
    callees_missing.status.success(),
    "callees failed: {}",
    String::from_utf8_lossy(&callees_missing.stderr)
  );
  let callees_json: Value =
    serde_json::from_slice(&callees_missing.stdout).expect("callees stdout JSON");
  let callee_ids: Vec<String> = callees_json["callees"]
    .as_array()
    .expect("callees array")
    .iter()
    .filter_map(|c| c["id"].as_str().map(str::to_owned))
    .collect();
  assert!(
    !callee_ids.iter().any(|id| id.starts_with("gql:")),
    "MissingPage must not CALL a gql node: {callees_json}"
  );

  cleanup_work_dir(&work);
}
