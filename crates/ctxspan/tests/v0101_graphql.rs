#[path = "common/mod.rs"]
mod common;

use std::path::PathBuf;

use ctxspan_core::GraphStore;
use serde_json::Value;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

fn indexed_fixture(prefix: &str, fixture: &str) -> PathBuf {
  let work = isolated_work_dir(prefix);
  let target = repo_root().join("fixtures").join(fixture);

  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();
  ctxspan_cmd(&work)
    .args(["index", target.to_str().unwrap()])
    .assert()
    .success();
  work
}

fn json_stdout(output: &std::process::Output) -> Value {
  serde_json::from_slice(&output.stdout).expect("JSON stdout")
}

fn gql_roots(work: &PathBuf) -> Vec<String> {
  let output = ctxspan_cmd(work)
    .args(["find", "gql:", "--contains"])
    .output()
    .expect("find gql roots");
  assert!(output.status.success());
  let found = json_stdout(&output);
  found["matches"]
    .as_array()
    .expect("matches")
    .iter()
    .filter(|m| m["kind"] == "gql")
    .map(|m| m["id"].as_str().expect("id").to_string())
    .collect()
}

#[test]
fn golden_v0101_graphql_roots() {
  let work = indexed_fixture("v0101-gql-roots-golden", "v0.10.1-graphql-roots");
  let golden = repo_root().join("fixtures/golden/v0.10.1-graphql-roots.json");

  ctxspan_cmd(&work)
    .args(["check", golden.to_str().unwrap()])
    .assert()
    .success();

  cleanup_work_dir(&work);
}

#[test]
fn golden_v0101_gql_alias() {
  let work = indexed_fixture("v0101-gql-alias-golden", "v0.10.1-gql-alias");
  let golden = repo_root().join("fixtures/golden/v0.10.1-gql-alias.json");

  ctxspan_cmd(&work)
    .args(["check", golden.to_str().unwrap()])
    .assert()
    .success();

  cleanup_work_dir(&work);
}

#[test]
fn namespace_root_reaches_collection() {
  let work = indexed_fixture("v0101-gql-roots-data", "v0.10.1-graphql-roots");

  let output = ctxspan_cmd(&work)
    .args(["route-to-data", "gql:Query.account", "--depth", "4"])
    .output()
    .expect("route-to-data");
  assert!(output.status.success());
  let data = json_stdout(&output);
  assert_eq!(data["status"], "ok");
  let edges = data["edges"].as_array().expect("edges");
  assert!(edges.iter().any(|e| {
    e["kind"] == "RESOLVES" && e["dst"] == "fn:src/schema/queries/account.js#count.resolve"
  }));
  assert!(edges.iter().any(|e| {
    e["kind"] == "CALLS" && e["dst"] == "fn:src/services/AccountService.js#AccountService.count"
  }));
  assert!(edges
    .iter()
    .any(|e| { e["kind"] == "READS" && e["dst"] == "collection:Account" }));

  cleanup_work_dir(&work);
}

#[test]
fn namespace_roots_are_root_operations_only() {
  let work = indexed_fixture("v0101-gql-roots-roots", "v0.10.1-graphql-roots");

  // ADR-035 adds nested `gql:Query.account.get` nodes. The root contract is the
  // 2-segment subset; read the store because `find gql:` is capped at
  // `DEFAULT_LIMIT = 50` and a real backend has far more than 50 gql nodes.
  let store = GraphStore::open(&work.join(".ctxspan/graph.db")).expect("open graph");
  let mut roots: Vec<String> = store
    .all_nodes()
    .expect("nodes")
    .into_iter()
    .filter(|node| {
      node.kind == "gql" && node.id.trim_start_matches("gql:").matches('.').count() == 1
    })
    .map(|node| node.id)
    .collect();
  roots.sort();
  assert_eq!(
    roots,
    vec![
      "gql:Mutation.audienceQuery",
      "gql:Query.account",
      "gql:Query.dataProviders",
      "gql:Query.dict",
      "gql:Query.order",
      "gql:Query.user",
      "gql:Query.vcs",
      "gql:Subscription.job",
    ],
    "the 2-segment gql subset must stay root operations only"
  );
  assert!(!roots.iter().any(|id| id.contains("broken")));
  assert!(!roots.iter().any(|id| id.contains("leak")));

  cleanup_work_dir(&work);
}

#[test]
fn client_alias_is_not_a_gql_node() {
  let work = indexed_fixture("v0101-gql-alias-roots", "v0.10.1-gql-alias");

  let roots = gql_roots(&work);
  assert_eq!(roots, vec!["gql:Query.project"]);

  cleanup_work_dir(&work);
}
