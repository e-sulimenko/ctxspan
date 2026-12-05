#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use serde_json::Value;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

fn fixture() -> PathBuf {
  repo_root().join("fixtures/v0.10-impact")
}

/// `init` + `index <fixture>` in an isolated work dir (the usual E2E pattern).
fn index_fixture(work: &Path) {
  ctxspan_cmd(work)
    .args(["init", "--force"])
    .assert()
    .success();
  ctxspan_cmd(work)
    .args(["index", fixture().to_str().unwrap()])
    .assert()
    .success();
}

fn impact_json(work: &Path, args: &[&str]) -> Value {
  let output = ctxspan_cmd(work)
    .arg("impact")
    .args(args)
    .arg("--format")
    .arg("json")
    .output()
    .expect("run ctxspan impact");
  assert!(
    output.status.success(),
    "impact failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  serde_json::from_slice(&output.stdout).expect("impact json")
}

fn ids(items: &Value, key: &str) -> Vec<String> {
  items
    .as_array()
    .expect("array")
    .iter()
    .map(|item| {
      if key == "affected" {
        item["node"]["id"].as_str().expect("node id").to_owned()
      } else {
        item["id"].as_str().expect("id").to_owned()
      }
    })
    .collect()
}

#[test]
fn impact_files_fullstack() {
  let work = isolated_work_dir("impact-files");
  index_fixture(&work);

  ctxspan_cmd(&work)
    .args(["impact", "--files", "src/users.ts"])
    .assert()
    .success()
    .stdout(predicate::str::contains("route:POST /api/users"))
    .stdout(predicate::str::contains("table:public.users"))
    .stdout(predicate::str::contains("column:public.users.user_id"))
    .stdout(predicate::str::contains("what to check"))
    .stdout(predicate::str::contains("possibly").not())
    .stdout(predicate::str::contains("safe").not())
    .stdout(predicate::str::contains("безопасно").not());

  cleanup_work_dir(&work);
}

#[test]
fn impact_json_contract() {
  let work = isolated_work_dir("impact-json");
  index_fixture(&work);

  let json = impact_json(&work, &["--files", "src/users.ts"]);
  assert_eq!(json["query"]["depth"], 3);
  assert_eq!(json["query"]["limit"], 50);
  assert_eq!(json["query"]["include_tests"], false);
  assert_eq!(json["schema"], "ctxspan.impact.v1");
  assert!(!json["advisory"].as_str().unwrap_or_default().is_empty());

  let affected = json["affected"].as_array().unwrap();
  assert!(!affected.is_empty());
  assert_eq!(json["summary"]["affected_nodes"], affected.len());
  assert_eq!(affected[0]["distance"], 1);
  assert!(!affected[0]["via"].as_array().unwrap().is_empty());
  assert!(affected[0]["relation"].is_string());
  assert!(affected[0]["severity"].is_string());
  assert!(json["files"][0]["matched_by"].is_string());
  assert!(json["unmatched_files"].is_array());
  assert!(json["unlinked"].is_array());

  cleanup_work_dir(&work);
}

#[test]
fn impact_markdown_shape() {
  let work = isolated_work_dir("impact-md");
  index_fixture(&work);

  let output = ctxspan_cmd(&work)
    .args([
      "impact",
      "--files",
      "src/users.ts",
      "src/nope.ts",
      "--format",
      "markdown",
    ])
    .output()
    .unwrap();
  assert!(output.status.success());
  let text = String::from_utf8_lossy(&output.stdout).to_string();

  assert!(text.contains("## ctxspan impact"));
  assert!(text.contains("possibly affected"));
  assert!(text.contains("What to check"));
  assert!(text.contains("Changed nodes"));
  assert!(text.contains("Not matched (1)"));
  assert!(text.contains("Static analysis only"));
  assert!(!text.contains("safe"));
  assert!(!text.contains("безопасно"));

  cleanup_work_dir(&work);
}

#[test]
fn impact_unmatched_file() {
  let work = isolated_work_dir("impact-unmatched");
  index_fixture(&work);

  let json = impact_json(&work, &["--files", "src/nope.ts"]);
  assert_eq!(json["unmatched_files"], serde_json::json!(["src/nope.ts"]));
  assert_eq!(json["summary"]["files_matched"], 0);
  assert_eq!(json["summary"]["files_unmatched"], 1);
  assert!(json
    .get("next_step")
    .and_then(Value::as_str)
    .unwrap_or_default()
    .contains("index"));

  cleanup_work_dir(&work);
}

#[test]
fn impact_backslash_path() {
  let work = isolated_work_dir("impact-backslash");
  index_fixture(&work);

  let forward = impact_json(&work, &["--files", "src/users.ts"]);
  let backward = impact_json(&work, &["--files", "src\\users.ts"]);
  assert_eq!(
    ids(&forward["changed"], "changed"),
    ids(&backward["changed"], "changed")
  );
  assert_eq!(
    ids(&forward["affected"], "affected"),
    ids(&backward["affected"], "affected")
  );
  assert_eq!(backward["files"][0]["path"], "src/users.ts");

  cleanup_work_dir(&work);
}

#[test]
fn impact_test_file_excluded_by_default() {
  let work = isolated_work_dir("impact-tests");
  index_fixture(&work);

  let default = impact_json(&work, &["--files", "src/users.spec.ts"]);
  assert_eq!(
    default["excluded_test_files"],
    serde_json::json!(["src/users.spec.ts"])
  );
  assert!(default["affected"].as_array().unwrap().is_empty());
  assert!(default["changed"].as_array().unwrap().is_empty());

  let with_tests = impact_json(&work, &["--files", "src/users.spec.ts", "--include-tests"]);
  assert!(!with_tests["changed"].as_array().unwrap().is_empty());
  assert!(with_tests.get("excluded_test_files").is_none());

  // A test *target* is hidden by default and visible with --include-tests.
  let default = impact_json(&work, &["--files", "src/users.ts"]);
  assert!(!ids(&default["affected"], "affected")
    .iter()
    .any(|id| id.contains(".spec.")));
  let with_tests = impact_json(&work, &["--files", "src/users.ts", "--include-tests"]);
  assert!(ids(&with_tests["affected"], "affected")
    .iter()
    .any(|id| id.contains(".spec.")));

  cleanup_work_dir(&work);
}

#[test]
fn impact_limit_one() {
  let work = isolated_work_dir("impact-limit");
  index_fixture(&work);

  let json = impact_json(&work, &["--files", "src/users.ts", "--limit", "1"]);
  assert_eq!(json["affected"].as_array().unwrap().len(), 1);
  assert!(json["summary"]["omitted_by_limit"].as_u64().unwrap() > 0);
  assert_eq!(json["summary"]["partial"], true);

  cleanup_work_dir(&work);
}

/// F1 regression: `--limit 1` must keep the louder farther target, not the
/// nearest low/medium one, because traversal is capped independently.
#[test]
fn impact_limit_keeps_farther_high_target() {
  let work = isolated_work_dir("impact-limit-loud");
  index_fixture(&work);

  for (file, distance) in [("src/leaf.ts", 3), ("src/app.ts", 2)] {
    let full = impact_json(&work, &["--files", file]);
    let page = impact_json(&work, &["--files", file, "--limit", "1"]);
    let affected = page["affected"].as_array().unwrap();
    assert_eq!(affected.len(), 1, "{file}: {page}");
    assert_eq!(affected[0]["severity"], "high", "{file}: {page}");
    assert_eq!(affected[0]["distance"], distance, "{file}: {page}");
    assert_eq!(page["summary"]["partial"], true, "{file}: {page}");
    assert_eq!(
      page["summary"]["omitted_by_limit"].as_u64().unwrap(),
      full["affected"].as_array().unwrap().len() as u64 - 1,
      "{file}: page + omitted must equal the full candidate set"
    );

    let output = impact_output(
      &work,
      &[
        "--files",
        file,
        "--limit",
        "1",
        "--format",
        "json",
        "--fail-on",
        "high",
      ],
    );
    assert_eq!(output.status.code(), Some(3), "{file}: {output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("matched"));
  }

  cleanup_work_dir(&work);
}

#[test]
fn impact_no_source_is_error() {
  let work = isolated_work_dir("impact-nosource");
  index_fixture(&work);

  ctxspan_cmd(&work)
    .arg("impact")
    .assert()
    .failure()
    .stderr(predicate::str::contains("--files"));

  cleanup_work_dir(&work);
}

#[test]
fn impact_depth_cap() {
  let work = isolated_work_dir("impact-depth");
  index_fixture(&work);

  ctxspan_cmd(&work)
    .args(["impact", "--files", "src/users.ts", "--depth", "6"])
    .assert()
    .failure()
    .stderr(predicate::str::contains("exceeds maximum 5"));

  ctxspan_cmd(&work)
    .args(["impact", "--files", "src/users.ts", "--limit", "0"])
    .assert()
    .failure()
    .stderr(predicate::str::contains("outside 1..=500"));

  cleanup_work_dir(&work);
}

#[test]
fn impact_stdin() {
  let work = isolated_work_dir("impact-stdin");
  index_fixture(&work);

  let output = ctxspan_cmd(&work)
    .args(["impact", "--stdin", "--format", "json"])
    .write_stdin("src/users.ts\nsrc/app.ts\n")
    .output()
    .unwrap();
  assert!(output.status.success());
  let json: Value = serde_json::from_slice(&output.stdout).unwrap();
  assert_eq!(json["query"]["sources"], serde_json::json!(["stdin"]));
  assert_eq!(json["query"]["files"].as_array().unwrap().len(), 2);
  assert_eq!(json["summary"]["files_matched"], 2);

  cleanup_work_dir(&work);
}

#[test]
fn impact_two_files_keep_nearest_effect_path() {
  let work = isolated_work_dir("impact-two-files");
  index_fixture(&work);

  // `src/app.ts` first: the route seed reaches data at distance 2, the handler file
  // is also changed, so the table/column must end up at distance 1 via the handler.
  let output = ctxspan_cmd(&work)
    .args(["impact", "--stdin", "--format", "json"])
    .write_stdin("src/app.ts\nsrc/users.ts\n")
    .output()
    .unwrap();
  assert!(output.status.success());
  let json: Value = serde_json::from_slice(&output.stdout).unwrap();
  let affected = json["affected"].as_array().unwrap();

  for id in ["table:public.users", "column:public.users.user_id"] {
    let item = affected
      .iter()
      .find(|item| item["node"]["id"] == id)
      .unwrap_or_else(|| panic!("{id} missing from affected"));
    assert_eq!(item["distance"], 1, "{id}");
    assert_eq!(item["direction"], "effect", "{id}");
    assert_eq!(item["relation"], "WRITES", "{id}");
    assert_eq!(
      item["via"],
      serde_json::json!(["fn:src/users.ts#createUser"]),
      "{id}"
    );
    assert!(
      (item["confidence"].as_f64().unwrap() - 0.85).abs() < 0.001,
      "{id}: {}",
      item["confidence"]
    );
    assert!(!item["via"]
      .as_array()
      .unwrap()
      .iter()
      .any(|via| via.as_str().unwrap_or_default().starts_with("route:")));
  }

  cleanup_work_dir(&work);
}

#[test]
fn impact_changed_order_ignores_file_order() {
  let work = isolated_work_dir("impact-order");
  index_fixture(&work);

  let forward = impact_json(&work, &["--files", "src/app.ts", "src/users.ts"]);
  let backward = impact_json(&work, &["--files", "src/users.ts", "src/app.ts"]);
  assert_eq!(
    ids(&forward["changed"], "changed"),
    ids(&backward["changed"], "changed")
  );

  let changed = forward["changed"].as_array().unwrap();
  let mut sorted = changed.clone();
  sorted.sort_by(|a, b| {
    (
      a["path"].as_str().unwrap_or(""),
      a["line"].as_u64().unwrap_or(0),
      a["id"].as_str().unwrap_or(""),
    )
      .cmp(&(
        b["path"].as_str().unwrap_or(""),
        b["line"].as_u64().unwrap_or(0),
        b["id"].as_str().unwrap_or(""),
      ))
  });
  assert_eq!(changed, &sorted);

  cleanup_work_dir(&work);
}

#[test]
fn impact_snapshot_matches_golden() {
  let work = isolated_work_dir("impact-golden");
  index_fixture(&work);

  let json = impact_json(
    &work,
    &["--files", "src/users.ts", "--depth", "3", "--limit", "50"],
  );

  let round3 = |key: &str| {
    let value = json["summary"][key].as_f64().unwrap_or_default();
    serde_json::json!((value * 1000.0).round() / 1000.0)
  };
  let projection = serde_json::json!({
    "changed": ids(&json["changed"], "changed"),
    "affected": json["affected"].as_array().unwrap().iter().map(|item| {
      serde_json::json!({
        "id": item["node"]["id"],
        "distance": item["distance"],
        "relation": item["relation"],
        "severity": item["severity"],
      })
    }).collect::<Vec<_>>(),
    "checklist": json["checklist"].as_array().unwrap().iter().map(|item| {
      item["node"]["id"].clone()
    }).collect::<Vec<_>>(),
    "severity_counts": json["summary"]["severity_counts"],
    "worst_severity": json["summary"]["worst_severity"],
    "confidence": {
      "min": round3("min_confidence"),
      "median": round3("median_confidence"),
      "low_edges": json["summary"]["low_confidence_edges"],
      "samples": json["summary"]["confidence_samples"],
    },
    "test_targets_excluded": json["summary"]["test_targets_excluded"],
    "summary": {
      "routes": json["summary"]["routes"],
      "tables": json["summary"]["tables"],
      "columns": json["summary"]["columns"],
      "env": json["summary"]["env"],
      "partial": json["summary"]["partial"],
    },
    "unmatched_files": json["unmatched_files"],
  });

  let golden_path = repo_root().join("fixtures/golden/v0.10-impact.json");
  let golden: Value =
    serde_json::from_str(&fs::read_to_string(&golden_path).unwrap()).expect("golden json");
  assert_eq!(golden["version"], 1);
  assert_eq!(golden["fixture"], "fixtures/v0.10-impact");
  for key in [
    "changed",
    "affected",
    "checklist",
    "severity_counts",
    "worst_severity",
    "confidence",
    "test_targets_excluded",
    "summary",
    "unmatched_files",
  ] {
    assert_eq!(projection[key], golden[key], "golden key `{key}` drifted");
  }

  cleanup_work_dir(&work);
}

#[test]
fn impact_multi_graph() {
  let work_a = isolated_work_dir("impact-multi-a");
  let work_b = isolated_work_dir("impact-multi-b");
  index_fixture(&work_a);
  index_fixture(&work_b);

  let config_a = work_a.join(".ctxspan/ctxspan.yaml");
  let config_b = work_b.join(".ctxspan/ctxspan.yaml");
  // `init` creates the repo dir; `--config` needs the yaml next to graph.db.
  ctxspan_config::Config::template().write(&config_a).unwrap();
  ctxspan_config::Config::template().write(&config_b).unwrap();

  let output = cargo_bin_cmd!("ctxspan")
    .args([
      "--config",
      config_a.to_str().unwrap(),
      "--config",
      config_b.to_str().unwrap(),
      "impact",
      "--files",
      "src/users.ts",
      "--format",
      "json",
    ])
    .env("CTXSPAN_HOME", work_a.join("_ctxspan_home"))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "impact failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  let json: Value = serde_json::from_slice(&output.stdout).unwrap();

  let changed = json["changed"].as_array().unwrap();
  assert!(!changed.is_empty());
  assert!(changed.iter().all(|node| node["root"].is_string()));
  let roots: std::collections::HashSet<&str> = changed
    .iter()
    .map(|node| node["root"].as_str().unwrap())
    .collect();
  assert_eq!(roots.len(), 2);
  assert_eq!(json["unmatched_files"], serde_json::json!([]));

  cleanup_work_dir(&work_a);
  cleanup_work_dir(&work_b);
}

#[test]
fn impact_does_not_regress_blast_radius() {
  let work = isolated_work_dir("impact-regress");
  index_fixture(&work);

  ctxspan_cmd(&work)
    .args(["blast-radius", "column:public.users.user_id"])
    .assert()
    .success()
    .stdout(predicate::str::contains("fn:src/users.ts#createUser"))
    .stdout(predicate::str::contains("route:POST /api/users"))
    .stdout(predicate::str::contains("fn:src/users.ts#getUser"));

  cleanup_work_dir(&work);
}

// --- P-06 severity / checklist / --fail-on -------------------------------

fn impact_output(work: &Path, args: &[&str]) -> std::process::Output {
  ctxspan_cmd(work)
    .arg("impact")
    .args(args)
    .output()
    .expect("run ctxspan impact")
}

fn target_json<'a>(json: &'a Value, id: &str) -> &'a Value {
  json["affected"]
    .as_array()
    .expect("affected")
    .iter()
    .find(|item| item["node"]["id"] == id)
    .unwrap_or_else(|| panic!("{id} missing from affected: {json}"))
}

#[test]
fn impact_severity_on_fixture() {
  let work = isolated_work_dir("impact-severity");
  index_fixture(&work);

  let json = impact_json(&work, &["--files", "src/users.ts"]);
  for id in [
    "route:POST /api/users",
    "route:GET /api/users/:id",
    "column:public.users.user_id",
    "table:public.users",
  ] {
    assert_eq!(target_json(&json, id)["severity"], "critical", "{id}");
  }
  assert_eq!(
    target_json(&json, "component:src/RegisterForm.tsx#RegisterForm")["severity"],
    "medium"
  );
  assert_eq!(target_json(&json, "mod:src/app")["severity"], "low");
  assert_eq!(json["summary"]["worst_severity"], "critical");

  cleanup_work_dir(&work);
}

#[test]
fn impact_severity_distance_three() {
  let work = isolated_work_dir("impact-severity-d3");
  index_fixture(&work);

  let json = impact_json(&work, &["--files", "src/leaf.ts"]);
  let deep = target_json(&json, "route:GET /api/deep");
  assert_eq!(deep["distance"], 3, "{deep}");
  assert_eq!(deep["severity"], "high", "{deep}");

  cleanup_work_dir(&work);
}

#[test]
fn impact_read_effect_is_high() {
  let work = isolated_work_dir("impact-read-effect");
  index_fixture(&work);

  let json = impact_json(&work, &["--files", "src/config.ts"]);
  let env = target_json(&json, "env:DATABASE_URL");
  assert_eq!(env["distance"], 1, "{env}");
  assert_eq!(env["direction"], "effect", "{env}");
  assert_eq!(env["relation"], "READS", "{env}");
  assert_eq!(env["severity"], "high", "{env}");

  cleanup_work_dir(&work);
}

#[test]
fn impact_checklist_contract() {
  let work = isolated_work_dir("impact-checklist");
  index_fixture(&work);

  let json = impact_json(&work, &["--files", "src/users.ts"]);
  let affected = json["affected"].as_array().unwrap();
  let checklist = json["checklist"].as_array().unwrap();
  assert!(!checklist.is_empty());
  assert!(checklist.len() <= 10);
  assert!(checklist.len() <= affected.len());

  let mut previous = "critical";
  let severities = ["low", "medium", "high", "critical"];
  let mut previous_rank = 0;
  for item in checklist {
    let rank = item["rank"].as_u64().unwrap();
    assert!(rank > previous_rank);
    previous_rank = rank;
    let severity = item["severity"].as_str().unwrap();
    assert!(
      severities
        .iter()
        .position(|value| *value == severity)
        .unwrap()
        <= severities
          .iter()
          .position(|value| *value == previous)
          .unwrap(),
      "severity must not increase: {previous} -> {severity}"
    );
    previous = severity;
    assert!(!item["why"].as_str().unwrap_or_default().is_empty());
    assert!(!item["via"].as_array().unwrap().is_empty());
    let id = item["node"]["id"].as_str().unwrap();
    assert!(
      affected.iter().any(|target| target["node"]["id"] == id),
      "{id} not in affected"
    );
  }

  cleanup_work_dir(&work);
}

#[test]
fn impact_fail_on_critical_exits_3() {
  let work = isolated_work_dir("impact-fail-on-3");
  index_fixture(&work);

  let output = impact_output(
    &work,
    &[
      "--files",
      "src/users.ts",
      "--format",
      "json",
      "--fail-on",
      "critical",
    ],
  );
  assert_eq!(output.status.code(), Some(3), "{output:?}");
  let json: Value = serde_json::from_slice(&output.stdout).expect("stdout stays valid JSON");
  assert_eq!(json["summary"]["worst_severity"], "critical");
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(stderr.contains("--fail-on"), "{stderr}");
  assert!(stderr.contains("matched"), "{stderr}");

  cleanup_work_dir(&work);
}

#[test]
fn impact_fail_on_no_match_exits_0() {
  let work = isolated_work_dir("impact-fail-on-0");
  index_fixture(&work);

  let output = impact_output(
    &work,
    &[
      "--files",
      "src/users.ts",
      "--format",
      "json",
      "--fail-on",
      "collection",
    ],
  );
  assert_eq!(output.status.code(), Some(0), "{output:?}");
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(!stderr.contains("matched"), "{stderr}");

  cleanup_work_dir(&work);
}

#[test]
fn impact_fail_on_kind_gate() {
  let work = isolated_work_dir("impact-fail-on-kind");
  index_fixture(&work);

  let env = impact_output(
    &work,
    &[
      "--files",
      "src/config.ts",
      "--format",
      "json",
      "--fail-on",
      "env",
    ],
  );
  assert_eq!(env.status.code(), Some(3), "{env:?}");

  let route = impact_output(
    &work,
    &[
      "--files",
      "src/config.ts",
      "--format",
      "json",
      "--fail-on",
      "route",
    ],
  );
  assert_eq!(route.status.code(), Some(0), "{route:?}");

  cleanup_work_dir(&work);
}

#[test]
fn impact_fail_on_high_includes_critical() {
  let work = isolated_work_dir("impact-fail-on-high");
  index_fixture(&work);

  let output = impact_output(
    &work,
    &[
      "--files",
      "src/users.ts",
      "--format",
      "json",
      "--fail-on",
      "high",
    ],
  );
  assert_eq!(output.status.code(), Some(3), "{output:?}");

  cleanup_work_dir(&work);
}

#[test]
fn impact_fail_on_invalid_value_exits_2() {
  let work = isolated_work_dir("impact-fail-on-invalid");
  index_fixture(&work);

  ctxspan_cmd(&work)
    .args(["impact", "--files", "src/users.ts", "--fail-on", "safe"])
    .assert()
    .code(2)
    .stdout(predicate::str::is_empty())
    .stderr(predicate::str::contains("invalid value"));

  cleanup_work_dir(&work);
}

#[test]
fn impact_fail_on_partial_warns() {
  let work = isolated_work_dir("impact-fail-on-partial");
  index_fixture(&work);

  let output = impact_output(
    &work,
    &[
      "--files",
      "src/users.ts",
      "--limit",
      "1",
      "--format",
      "json",
      "--fail-on",
      "critical",
    ],
  );
  assert_eq!(output.status.code(), Some(3), "{output:?}");
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(stderr.contains("partial"), "{stderr}");
  assert!(stderr.contains("--fail-on"), "{stderr}");

  cleanup_work_dir(&work);
}

#[test]
fn impact_fail_on_keeps_report() {
  let work = isolated_work_dir("impact-fail-on-report");
  index_fixture(&work);

  let plain = impact_json(&work, &["--files", "src/users.ts"]);
  let gated = impact_output(
    &work,
    &[
      "--files",
      "src/users.ts",
      "--format",
      "json",
      "--fail-on",
      "critical",
    ],
  );
  assert_eq!(gated.status.code(), Some(3));
  let gated: Value = serde_json::from_slice(&gated.stdout).unwrap();
  for key in ["affected", "summary", "checklist"] {
    assert_eq!(plain[key], gated[key], "`{key}` changed under --fail-on");
  }

  cleanup_work_dir(&work);
}

#[test]
fn impact_text_groups_by_severity() {
  let work = isolated_work_dir("impact-text-severity");
  index_fixture(&work);

  let output = impact_output(&work, &["--files", "src/users.ts"]);
  assert!(output.status.success());
  let text = String::from_utf8_lossy(&output.stdout);
  assert!(text.contains("what to check first"), "{text}");
  assert!(text.contains("CRITICAL"), "{text}");
  assert!(text.contains("MEDIUM"), "{text}");
  assert!(text.contains("LOW"), "{text}");
  assert!(text.contains("severity:"), "{text}");
  assert!(text.contains("critical ="), "{text}");
  assert!(!text.contains("safe"), "{text}");
  assert!(!text.contains("безопасно"), "{text}");

  cleanup_work_dir(&work);
}

#[test]
fn impact_markdown_checklist() {
  let work = isolated_work_dir("impact-md-checklist");
  index_fixture(&work);

  let output = impact_output(&work, &["--files", "src/users.ts", "--format", "markdown"]);
  assert!(output.status.success());
  let text = String::from_utf8_lossy(&output.stdout);
  assert!(text.contains("### What to check first"), "{text}");
  assert!(text.contains("| # | Severity | Node | Kind | Dist | Where | Via | Conf |"));
  assert!(text.contains("Worst: critical"), "{text}");
  assert!(text.contains("Changed nodes"), "{text}");
  assert!(text.contains("Static analysis only"), "{text}");

  cleanup_work_dir(&work);
}

#[test]
fn impact_tests_excluded_message() {
  let work = isolated_work_dir("impact-tests-message");
  index_fixture(&work);

  let output = impact_output(
    &work,
    &["--files", "e2e/checkout.e2e-spec.ts", "--format", "json"],
  );
  assert!(output.status.success());
  let json: Value = serde_json::from_slice(&output.stdout).unwrap();
  assert_eq!(
    json["excluded_test_files"],
    serde_json::json!(["e2e/checkout.e2e-spec.ts"])
  );

  let text = impact_output(&work, &["--files", "e2e/checkout.e2e-spec.ts"]);
  let text = String::from_utf8_lossy(&text.stdout);
  assert!(text.contains("tests:"), "{text}");

  // The same file contributes a hidden test target for src/users.ts.
  let json = impact_json(&work, &["--files", "src/users.ts"]);
  assert!(
    json["summary"]["test_targets_excluded"].as_u64().unwrap() >= 1,
    "{json}"
  );

  cleanup_work_dir(&work);
}

#[test]
fn impact_include_tests_low() {
  let work = isolated_work_dir("impact-include-tests-low");
  index_fixture(&work);

  let json = impact_json(&work, &["--files", "src/users.ts", "--include-tests"]);
  let spec = json["affected"]
    .as_array()
    .unwrap()
    .iter()
    .find(|item| {
      item["node"]["id"]
        .as_str()
        .unwrap_or_default()
        .contains(".spec.")
    })
    .expect("spec target included");
  assert_eq!(spec["severity"], "low", "{spec}");
  assert_eq!(json["summary"]["test_targets_excluded"], 0);

  cleanup_work_dir(&work);
}

// --- temp git repository tests -------------------------------------------

fn git_available() -> bool {
  Command::new("git")
    .arg("--version")
    .output()
    .map(|output| output.status.success())
    .unwrap_or(false)
}

fn git(work: &Path, args: &[&str]) {
  let status = Command::new("git")
    .current_dir(work)
    .args([
      "-c",
      "user.name=ctxspan",
      "-c",
      "user.email=ctxspan@example.invalid",
      "-c",
      "commit.gpgsign=false",
      "-c",
      "init.defaultBranch=main",
    ])
    .args(args)
    .status()
    .expect("run git");
  assert!(status.success(), "git {args:?} failed");
}

fn copy_dir(from: &Path, to: &Path) {
  fs::create_dir_all(to).unwrap();
  for entry in fs::read_dir(from).unwrap() {
    let entry = entry.unwrap();
    let source = entry.path();
    let target = to.join(entry.file_name());
    if source.is_dir() {
      copy_dir(&source, &target);
    } else {
      fs::copy(&source, &target).unwrap();
    }
  }
}

/// Fixture copied into `work`, indexed, then committed as the base commit.
/// `init` runs before `git init` so its `.gitignore` is tracked, not untracked noise.
fn git_work_dir(prefix: &str) -> PathBuf {
  let work = isolated_work_dir(prefix);
  copy_dir(&fixture(), &work);
  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();
  ctxspan_cmd(&work).args(["index", "."]).assert().success();
  git(&work, &["init"]);
  git(&work, &["add", "-A"]);
  git(&work, &["commit", "-m", "base"]);
  work
}

#[test]
fn impact_working_tree_temp_git_repo() {
  if !git_available() {
    eprintln!("git not found; skipping impact_working_tree_temp_git_repo");
    return;
  }
  let work = git_work_dir("impact-git-worktree");

  let clean = impact_json(&work, &["--working-tree"]);
  assert_eq!(clean["query"]["files"], serde_json::json!([]));

  let users = work.join("src/users.ts");
  let mut text = fs::read_to_string(&users).unwrap();
  text.push_str("\nexport const touched = true;\n");
  fs::write(&users, text).unwrap();
  fs::write(
    work.join("src/extra.ts"),
    "export function extra() { return 1; }\n",
  )
  .unwrap();

  let json = impact_json(&work, &["--working-tree"]);
  assert_eq!(
    json["query"]["sources"],
    serde_json::json!(["working_tree"])
  );
  let files: Vec<&str> = json["query"]["files"]
    .as_array()
    .unwrap()
    .iter()
    .map(|file| file.as_str().unwrap())
    .collect();
  assert!(files.contains(&"src/users.ts"), "{files:?}");
  assert!(files.contains(&"src/extra.ts"), "{files:?}");
  assert!(json["summary"]["files_matched"].as_u64().unwrap() >= 1);

  cleanup_work_dir(&work);
}

#[test]
fn impact_staged_temp_git_repo() {
  if !git_available() {
    eprintln!("git not found; skipping impact_staged_temp_git_repo");
    return;
  }
  let work = git_work_dir("impact-git-staged");

  let users = work.join("src/users.ts");
  let mut text = fs::read_to_string(&users).unwrap();
  text.push_str("\nexport const staged = true;\n");
  fs::write(&users, text).unwrap();
  git(&work, &["add", "src/users.ts"]);

  let staged = impact_json(&work, &["--staged"]);
  assert_eq!(staged["query"]["sources"], serde_json::json!(["staged"]));
  assert_eq!(
    staged["query"]["files"],
    serde_json::json!(["src/users.ts"])
  );

  let working_tree = impact_json(&work, &["--working-tree"]);
  assert!(working_tree["query"]["files"]
    .as_array()
    .unwrap()
    .iter()
    .any(|file| file == "src/users.ts"));

  cleanup_work_dir(&work);
}

#[test]
fn impact_since_two_commits() {
  if !git_available() {
    eprintln!("git not found; skipping impact_since_two_commits");
    return;
  }
  let work = git_work_dir("impact-git-since");

  let users = work.join("src/users.ts");
  let mut text = fs::read_to_string(&users).unwrap();
  text.push_str("\nexport const commit_a = true;\n");
  fs::write(&users, text).unwrap();
  git(&work, &["add", "-A"]);
  git(&work, &["commit", "-m", "a"]);

  let app = work.join("src/app.ts");
  let mut text = fs::read_to_string(&app).unwrap();
  text.push_str("\nexport const commit_b = true;\n");
  fs::write(&app, text).unwrap();
  git(&work, &["add", "-A"]);
  git(&work, &["commit", "-m", "b"]);

  let last = impact_json(&work, &["--since", "HEAD~1"]);
  assert_eq!(last["query"]["files"], serde_json::json!(["src/app.ts"]));

  let both = impact_json(&work, &["--since", "HEAD~2"]);
  let files: Vec<&str> = both["query"]["files"]
    .as_array()
    .unwrap()
    .iter()
    .map(|file| file.as_str().unwrap())
    .collect();
  assert_eq!(files.len(), 2, "{files:?}");
  assert!(files.contains(&"src/app.ts"));
  assert!(files.contains(&"src/users.ts"));

  cleanup_work_dir(&work);
}
