#[path = "common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};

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

fn run_json(work: &Path, args: &[&str]) -> Value {
  let output = ctxspan_cmd(work).args(args).output().expect("run ctxspan");
  assert!(
    output.status.success(),
    "ctxspan {:?} failed: {}",
    args,
    String::from_utf8_lossy(&output.stderr)
  );
  json_stdout(&output)
}

fn gql_ids(work: &Path) -> Vec<String> {
  let store = GraphStore::open(&work.join(".ctxspan/graph.db")).expect("open graph");
  let mut ids: Vec<String> = store
    .all_nodes()
    .expect("nodes")
    .into_iter()
    .filter(|node| node.kind == "gql")
    .map(|node| node.id)
    .collect();
  ids.sort();
  ids
}

#[test]
fn golden_v0102_graphql_nested() {
  let work = indexed_fixture("v0102-gql-nested-golden", "v0.10.2-graphql-nested");
  let golden = repo_root().join("fixtures/golden/v0.10.2-graphql-nested.json");

  ctxspan_cmd(&work)
    .args(["check", golden.to_str().unwrap()])
    .assert()
    .success();

  cleanup_work_dir(&work);
}

#[test]
fn golden_v0102_gql_crud() {
  let work = indexed_fixture("v0102-gql-crud-golden", "v0.10.2-gql-crud");
  let golden = repo_root().join("fixtures/golden/v0.10.2-gql-crud.json");

  ctxspan_cmd(&work)
    .args(["check", golden.to_str().unwrap()])
    .assert()
    .success();

  cleanup_work_dir(&work);
}

#[test]
fn nested_ids_match_the_expected_set() {
  let work = indexed_fixture("v0102-gql-nested-ids", "v0.10.2-graphql-nested");

  // Read the store, not `find gql:`: the CLI caps a page at DEFAULT_LIMIT = 50
  // (`query.rs`), which a 400-node backend would truncate.
  assert_eq!(
    gql_ids(&work),
    vec![
      "gql:Mutation.audienceQuery",
      "gql:Mutation.audienceQuery.advertiser",
      "gql:Mutation.audienceQuery.advertiser.archive",
      "gql:Mutation.audienceQuery.advertiser.create",
      "gql:Mutation.audienceQuery.advertiser.createOrMerge",
      "gql:Mutation.audienceQuery.advertiser.createOrReplace",
      "gql:Mutation.audienceQuery.advertiser.merge",
      "gql:Mutation.audienceQuery.advertiser.remove",
      "gql:Mutation.audienceQuery.advertiser.replace",
      "gql:Mutation.loose",
      "gql:Mutation.loose.create",
      "gql:Mutation.loose.createOrMerge",
      "gql:Mutation.loose.createOrReplace",
      "gql:Mutation.loose.merge",
      "gql:Mutation.loose.remove",
      "gql:Mutation.loose.replace",
      "gql:Query.account",
      "gql:Query.account.count",
      "gql:Query.account.get",
      "gql:Query.account.list",
      "gql:Query.activityLog",
      "gql:Query.activityLog.get",
      "gql:Query.activityLog.list",
      "gql:Query.activityLog.stamp",
      "gql:Query.broken",
      "gql:Query.broken.get",
      "gql:Query.broken.list",
      "gql:Query.broken.safe",
      "gql:Query.broken.stamp",
      "gql:Query.mda",
      "gql:Query.mda.metadataAggregatorInstance",
      "gql:Query.mda.metadataAggregatorInstance.get",
      "gql:Query.mda.metadataAggregatorInstance.list",
      "gql:Query.order",
      "gql:Query.order.calcReport",
      "gql:Query.order.get",
      "gql:Query.order.list",
      "gql:Query.panel",
      "gql:Query.panel.get",
      "gql:Query.panel.getDistinctByRegex",
      "gql:Query.segment",
      "gql:Query.segment.getPanelSize",
    ]
  );

  cleanup_work_dir(&work);
}

#[test]
fn crud_leaf_reaches_the_mongo_collection() {
  let work = indexed_fixture("v0102-gql-crud-data", "v0.10.2-gql-crud");

  let data = run_json(
    &work,
    &["route-to-data", "gql:Query.job.list", "--depth", "4"],
  );
  assert_eq!(data["status"], "ok");
  let edges = data["edges"].as_array().expect("edges");
  assert!(
    edges
      .iter()
      .any(|edge| edge["kind"] == "READS" && edge["dst"] == "collection:Job"),
    "{edges:?}"
  );
  assert!(edges.iter().any(|edge| {
    edge["kind"] == "RESOLVES" && edge["dst"] == "fn:src/services/JobService.ts#JobService.list"
  }));

  // Cross-extractor guard: the `collection:Job` node really belongs to the
  // Mongo extractor, not to a made-up GraphQL node.
  let store = GraphStore::open(&work.join(".ctxspan/graph.db")).expect("open graph");
  let collection = store
    .get_node("collection:Job")
    .expect("get node")
    .expect("collection:Job node");
  assert_eq!(collection.kind, "collection");
  assert_eq!(collection.path.as_deref(), Some("src/models/Job.js"));

  // A generated leaf on an unprovable service stays `no_data`.
  let unknown = run_json(&work, &["route-to-data", "gql:Query.unknown.list"]);
  assert_eq!(unknown["status"], "unlinked");
  assert_eq!(unknown["unlinked_kind"], "no_data");

  cleanup_work_dir(&work);
}

#[test]
fn impact_from_schema_file_reaches_collection() {
  let work = indexed_fixture("v0102-gql-crud-impact", "v0.10.2-gql-crud");

  let impact = run_json(
    &work,
    &[
      "impact",
      "--files",
      "src/schema/queries/job.js",
      "--format",
      "json",
    ],
  );
  let affected = impact["affected"].as_array().expect("affected");
  let collection = affected
    .iter()
    .find(|item| item["node"]["id"] == "collection:Job")
    .unwrap_or_else(|| panic!("collection:Job not affected: {impact}"));
  assert_eq!(collection["relation"], "READS");

  cleanup_work_dir(&work);
}

#[test]
fn coverage_counts_root_operations_only() {
  let work = indexed_fixture("v0102-gql-crud-coverage", "v0.10.2-gql-crud");

  let coverage = run_json(&work, &["coverage"]);
  // Every root has a `commonResolve`; the unprovable nested leaf is not a hole.
  assert_eq!(coverage["summary"]["gql_without_resolves"], 0);
  // P-38 reads close the Job/Order collections.
  assert_eq!(coverage["summary"]["collection_without_reads_writes"], 0);
  assert_eq!(coverage["summary"]["total_holes"], 0);
  assert_eq!(coverage["holes"].as_array().expect("holes").len(), 0);

  cleanup_work_dir(&work);
}

#[test]
fn explain_contains_is_not_a_hole() {
  let work = indexed_fixture("v0102-gql-crud-explain", "v0.10.2-gql-crud");

  let explain = run_json(&work, &["explain", "gql:Query.job.list", "--json"]);
  let incoming = explain["incoming"].as_array().expect("incoming");
  let contains = incoming
    .iter()
    .find(|edge| edge["edge_kind"] == "CONTAINS")
    .unwrap_or_else(|| panic!("no CONTAINS: {explain}"));
  assert_eq!(contains["id"], "gql:Query.job");
  assert_eq!(
    contains["why"],
    "a schema declaration contains this field or column"
  );

  let outgoing = explain["outgoing"].as_array().expect("outgoing");
  let reads = outgoing
    .iter()
    .find(|edge| edge["edge_kind"] == "READS" && edge["id"] == "collection:Job")
    .unwrap_or_else(|| panic!("no READS: {outgoing:?}"));
  // D-5: the direct gql → collection edge says what it means.
  assert_eq!(reads["why"], "the operation reads this collection");

  cleanup_work_dir(&work);
}
