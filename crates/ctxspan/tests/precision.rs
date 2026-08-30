#[path = "common/mod.rs"]
mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use assert_cmd::cargo::cargo_bin_cmd;
use serde::Deserialize;
use serde_json::Value;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

const MIN_SCORE: f64 = 0.80;

#[derive(Debug, Deserialize)]
struct CallsGolden {
  fixture: String,
  edges: Vec<CallEdge>,
  absent: CallsAbsent,
}

#[derive(Debug, Deserialize)]
struct CallEdge {
  caller: String,
  callee: String,
  query: String,
}

#[derive(Debug, Deserialize)]
struct CallsAbsent {
  callers_query: String,
  no_callees: String,
}

#[derive(Debug, Deserialize)]
struct HandlesGolden {
  fixture: String,
  edges: Vec<HandleEdge>,
}

#[derive(Debug, Deserialize)]
struct HandleEdge {
  route: String,
  handler: String,
  query: String,
}

#[derive(Debug)]
struct Scores {
  tp: usize,
  fp: usize,
  fn_: usize,
}

impl Scores {
  fn precision(&self) -> f64 {
    ratio(self.tp, self.tp + self.fp)
  }

  fn recall(&self) -> f64 {
    ratio(self.tp, self.tp + self.fn_)
  }

  fn summary(&self) -> String {
    format!(
      "TP={} FP={} FN={} precision={:.2} recall={:.2}",
      self.tp,
      self.fp,
      self.fn_,
      self.precision(),
      self.recall()
    )
  }
}

fn ratio(num: usize, den: usize) -> f64 {
  if den == 0 {
    0.0
  } else {
    num as f64 / den as f64
  }
}

fn init_and_index(work: &Path, fixture: &Path) {
  cargo_bin_cmd!("ctxspan")
    .current_dir(work)
    .args(["init", "--force"])
    .assert()
    .success();

  cargo_bin_cmd!("ctxspan")
    .current_dir(work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();
}

fn cli_json(work: &Path, args: &[&str]) -> Value {
  let output = cargo_bin_cmd!("ctxspan")
    .current_dir(work)
    .args(args)
    .output()
    .expect("run ctxspan");
  assert!(
    output.status.success(),
    "ctxspan {} failed: {}",
    args.join(" "),
    String::from_utf8_lossy(&output.stderr)
  );
  serde_json::from_slice(&output.stdout).unwrap_or_else(|err| {
    panic!(
      "stdout JSON for {}: {err}; stdout={}",
      args.join(" "),
      String::from_utf8_lossy(&output.stdout)
    )
  })
}

fn caller_ids(json: &Value) -> BTreeSet<String> {
  json["callers"]
    .as_array()
    .expect("callers array")
    .iter()
    .filter_map(|n| n["id"].as_str().map(str::to_owned))
    .collect()
}

fn handles_out_ids(json: &Value) -> BTreeSet<String> {
  json["references"]
    .as_array()
    .expect("references array")
    .iter()
    .filter(|r| r["edge_kind"] == "HANDLES" && r["direction"] == "out")
    .filter_map(|r| r["id"].as_str().map(str::to_owned))
    .collect()
}

fn score_expected(
  expected_by_query: &BTreeMap<String, BTreeSet<String>>,
  actual_by_query: &BTreeMap<String, BTreeSet<String>>,
) -> Scores {
  let mut tp = 0;
  let mut fp = 0;
  let mut fn_ = 0;
  for (query, expected) in expected_by_query {
    let actual = actual_by_query.get(query).cloned().unwrap_or_default();
    for id in expected {
      if actual.contains(id) {
        tp += 1;
      } else {
        fn_ += 1;
      }
    }
    for id in &actual {
      if !expected.contains(id) {
        fp += 1;
      }
    }
  }
  Scores { tp, fp, fn_ }
}

fn assert_threshold(label: &str, scores: &Scores) {
  eprintln!("{label}: {}", scores.summary());
  assert!(
    scores.precision() + f64::EPSILON >= MIN_SCORE,
    "{label} precision < {MIN_SCORE}: {}",
    scores.summary()
  );
  assert!(
    scores.recall() + f64::EPSILON >= MIN_SCORE,
    "{label} recall < {MIN_SCORE}: {}",
    scores.summary()
  );
}

#[test]
fn precision_rust_mini_calls() {
  let workspace = repo_root();
  let golden: CallsGolden = serde_json::from_slice(
    &std::fs::read(workspace.join("fixtures/golden/v0.6-precision-calls.json"))
      .expect("read v0.6-precision-calls.json"),
  )
  .expect("parse v0.6-precision-calls.json");

  let work = isolated_work_dir("precision-calls");
  init_and_index(&work, &workspace.join(&golden.fixture));

  let mut expected: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
  for edge in &golden.edges {
    expected
      .entry(edge.query.clone())
      .or_default()
      .insert(edge.caller.clone());
  }

  let mut actual: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
  for edge in &golden.edges {
    let json = cli_json(&work, &["callers", &edge.query]);
    assert_eq!(
      json["resolved_id"].as_str(),
      Some(edge.callee.as_str()),
      "callers {} must resolve to {}: {json}",
      edge.query,
      edge.callee
    );
    actual.insert(edge.query.clone(), caller_ids(&json));
  }

  let scores = score_expected(&expected, &actual);
  assert_threshold("rust-mini CALLS", &scores);

  let drop_json = cli_json(&work, &["callers", &golden.absent.callers_query]);
  assert!(
    drop_json["resolved_id"].is_null(),
    "N-10: rust-mini must not seed a drop fn; callers drop: {drop_json}"
  );
  assert!(
    caller_ids(&drop_json).is_empty(),
    "N-10: callers drop must be empty: {drop_json}"
  );

  let ext = cli_json(&work, &["callees", &golden.absent.no_callees]);
  let callees = ext["callees"].as_array().expect("callees array");
  assert!(
    callees.is_empty(),
    "negative_external must have no seed callees (std::mem::drop absent): {ext}"
  );

  cleanup_work_dir(&work);
}

#[test]
fn precision_fullstack_handles() {
  let workspace = repo_root();
  let golden: HandlesGolden = serde_json::from_slice(
    &std::fs::read(workspace.join("fixtures/golden/v0.6-precision-handles.json"))
      .expect("read v0.6-precision-handles.json"),
  )
  .expect("parse v0.6-precision-handles.json");

  let work = isolated_work_dir("precision-handles");
  init_and_index(&work, &workspace.join(&golden.fixture));

  let mut expected: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
  let mut route_ids = BTreeSet::new();
  for edge in &golden.edges {
    expected
      .entry(edge.query.clone())
      .or_default()
      .insert(edge.handler.clone());
    route_ids.insert(edge.route.clone());
  }

  let mut actual: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
  for edge in &golden.edges {
    let json = cli_json(&work, &["references", &edge.query]);
    assert_eq!(
      json["resolved_id"].as_str(),
      Some(edge.route.as_str()),
      "references {} must resolve to {}: {json}",
      edge.query,
      edge.route
    );
    actual.insert(edge.query.clone(), handles_out_ids(&json));
  }

  let scores = score_expected(&expected, &actual);
  assert_threshold("fullstack-slice HANDLES", &scores);

  let coverage = cli_json(&work, &["coverage"]);
  let holes: Vec<String> = coverage["holes"]
    .as_array()
    .expect("holes array")
    .iter()
    .filter_map(|h| h["id"].as_str().map(str::to_owned))
    .collect();
  for route in &route_ids {
    assert!(
      !holes.iter().any(|id| id == route),
      "audited route {route} must not be a coverage hole: {coverage}"
    );
  }

  cleanup_work_dir(&work);
}
