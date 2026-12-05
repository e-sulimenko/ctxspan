#[path = "common/mod.rs"]
mod common;

use std::path::PathBuf;

use serde_json::Value;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

fn indexed_fixture(prefix: &str) -> PathBuf {
  let work = isolated_work_dir(prefix);
  let fixture = repo_root().join("fixtures/v0.9-usage");

  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();
  ctxspan_cmd(&work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();
  work
}

fn json_stdout(output: &std::process::Output) -> Value {
  serde_json::from_slice(&output.stdout).expect("JSON stdout")
}

#[test]
fn golden_v09_usage() {
  let work = indexed_fixture("v09-usage-golden");
  let golden = repo_root().join("fixtures/golden/v0.9-usage.json");

  ctxspan_cmd(&work)
    .args(["check", golden.to_str().unwrap()])
    .assert()
    .success();

  cleanup_work_dir(&work);
}

#[test]
fn find_falls_back_to_contains() {
  let work = indexed_fixture("v09-usage-find");

  let output = ctxspan_cmd(&work)
    .args(["find", "Service"])
    .output()
    .expect("find");
  assert!(output.status.success());
  let found = json_stdout(&output);
  assert_eq!(found["matched_by"], "contains");
  assert_eq!(found["status"], "ok");
  let matches = found["matches"].as_array().expect("matches");
  assert!(matches
    .iter()
    .any(|m| m["id"] == "class:src/services/order.js#OrderService"));
  assert!(matches
    .iter()
    .any(|m| m["id"] == "fn:src/services/factory.js#getServiceForModel"));

  cleanup_work_dir(&work);
}

#[test]
fn graphql_operation_reaches_collection() {
  let work = indexed_fixture("v09-usage-gql");

  let output = ctxspan_cmd(&work)
    .args(["route-to-data", "gql:Query.orders", "--depth", "4"])
    .output()
    .expect("route-to-data");
  assert!(output.status.success());
  let data = json_stdout(&output);
  assert_eq!(data["status"], "ok");
  let edges = data["edges"].as_array().expect("edges");
  assert!(edges.iter().any(|e| {
    e["kind"] == "RESOLVES" && e["dst"] == "fn:src/schema/queries/orders.js#orders.resolve"
  }));
  assert!(edges.iter().any(|e| {
    e["kind"] == "CALLS" && e["dst"] == "fn:src/services/order.js#OrderService.getById"
  }));
  assert!(edges
    .iter()
    .any(|e| { e["kind"] == "READS" && e["dst"] == "collection:Order" }));

  cleanup_work_dir(&work);
}

#[test]
fn express_route_reaches_collection() {
  let work = indexed_fixture("v09-usage-route");

  let output = ctxspan_cmd(&work)
    .args(["route-to-data", "route:POST /orders", "--depth", "4"])
    .output()
    .expect("route-to-data");
  assert!(output.status.success());
  let data = json_stdout(&output);
  let edges = data["edges"].as_array().expect("edges");
  assert!(edges
    .iter()
    .any(|e| { e["kind"] == "HANDLES" && e["dst"] == "fn:src/controllers/order.js#createOrder" }));
  assert!(edges.iter().any(|e| {
    e["kind"] == "CALLS" && e["dst"] == "fn:src/services/factory.js#getServiceForModel"
  }));
  assert!(edges
    .iter()
    .any(|e| { e["kind"] == "WRITES" && e["dst"] == "collection:Order" }));

  cleanup_work_dir(&work);
}

#[test]
fn noop_incremental_index_is_fresh() {
  let work = indexed_fixture("v09-usage-stale");

  ctxspan_cmd(&work).args(["index", "."]).assert().success();

  let output = ctxspan_cmd(&work).args(["stats"]).output().expect("stats");
  assert!(output.status.success());
  let stats = json_stdout(&output);
  let age = stats["index_age_seconds"]
    .as_u64()
    .expect("index_age_seconds after an index run");
  assert!(age <= 5, "index_age_seconds={age}");

  cleanup_work_dir(&work);
}
