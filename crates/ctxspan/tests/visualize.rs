#[path = "common/mod.rs"]
mod common;

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use predicates::prelude::*;
use serde_json::Value;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, spawn_ctxspan};
use ctxspan_core::{Edge, ExtractResult, GraphStore, Node};

#[test]
fn visualize_fails_without_graph_db() {
  let repo = isolated_work_dir("visualize-no-db");
  ctxspan_cmd(&repo).arg("init").assert().success();
  ctxspan_cmd(&repo)
    .arg("visualize")
    .assert()
    .failure()
    .stderr(predicate::str::contains("graph database not found"));
  cleanup_work_dir(&repo);
}

#[test]
fn visualize_serves_cycle_find_and_page() {
  let work = isolated_work_dir("visualize-http");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_cycle_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, body) = http_get(&viz.url, "/api/cycles?kind=CALLS");
  assert_eq!(status, 200, "{body}");
  assert!(body.contains("fn:viz::alpha"), "{body}");
  assert!(body.contains("fn:viz::beta"), "{body}");

  let (status, body) = http_get(&viz.url, "/api/callers?id=fn:viz::alpha");
  assert_eq!(status, 200, "{body}");
  assert!(body.contains("fn:viz::beta"), "{body}");

  let (status, body) = http_get(
    &viz.url,
    "/api/module-path?from=fn:viz::alpha&to=fn:viz::beta",
  );
  assert_eq!(status, 200, "{body}");
  assert!(body.contains("\"status\":\"same\""), "{body}");

  let (status, _) = http_get(&viz.url, "/api/open?path=../secret");
  assert_eq!(status, 400);

  let (status, body) = http_get(&viz.url, "/api/find?q=viz_alpha");
  assert_eq!(status, 200, "{body}");
  assert!(body.contains("viz_alpha"), "{body}");

  let (status, body) = http_get(&viz.url, "/");
  assert_eq!(status, 200, "GET / failed");
  assert!(
    body.contains("cytoscape.min.js") || body.contains("type=\"search\""),
    "GET / is not the visualizer:\n{body}"
  );
  assert!(
    body.contains("Оставить отмеченные"),
    "node card is missing from the page:\n{body}"
  );

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_meta_has_root_and_p0_page_markers() {
  let work = isolated_work_dir("visualize-p0");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);

  let (status, body) = http_get(&viz.url, "/api/meta");
  assert_eq!(status, 200, "{body}");
  let meta: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  let root = meta["root"]
    .as_str()
    .unwrap_or_else(|| panic!("`root` is missing from /api/meta: {body}"));
  assert!(!root.is_empty(), "`root` is empty: {body}");
  assert!(
    meta["total_nodes"].as_u64().unwrap_or(0) > 0,
    "stats fields stay intact: {body}"
  );

  // The impact form sends the same repeated `files` parameter as the CLI.
  let (status, body) = http_get(
    &viz.url,
    "/api/impact?files=src/http.rs&files=db/schema.sql&include_tests=0",
  );
  assert_eq!(status, 200, "{body}");
  let impact: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert!(
    impact["summary"]["files"].as_u64().unwrap_or(0) >= 2,
    "both files are resolved: {body}"
  );

  let (status, html) = http_get(&viz.url, "/");
  assert_eq!(status, 200, "GET / failed");
  for marker in [
    "id=\"impact-files\"",
    "id=\"impact-run\"",
    "id=\"impact-tests\"",
    "id=\"impact-seeds\"",
    "id=\"start-card\"",
    "id=\"fit\"",
    "id=\"card-impact-raw\"",
    "Диагностика",
    "Обзор",
    "Оставить отмеченные",
  ] {
    assert!(html.contains(marker), "page marker missing: {marker}");
  }
  assert!(
    html.contains("module-focus"),
    "module click must use a fitted layout"
  );
  assert!(
    html.contains("в файле"),
    "the file node count needs an explicit label"
  );
  assert!(
    !html.contains("impact-refresh"),
    "the dead recompute button is still in the page"
  );
  assert!(
    html.contains("no-label") && html.contains("no-label-node"),
    "semantic zoom classes are missing"
  );
  assert!(
    html.contains("function fitFocusIds"),
    "target focus helper is missing"
  );
  assert!(
    html.contains("Без статических связей"),
    "collapsed unlinked wrapper is missing"
  );
  assert!(html.len() < 512 * 1024, "page is {} bytes", html.len());

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_serves_hubs_route_coverage_and_boundaries() {
  let work = isolated_work_dir("visualize-slice2");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);

  let (status, body) = http_get(&viz.url, "/api/hubs");
  assert_eq!(status, 200, "{body}");
  let hubs: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  let most = hubs["most_called"]
    .as_array()
    .unwrap_or_else(|| panic!("most_called missing: {body}"));
  assert_eq!(most[0]["id"], "fn:hub::many", "{body}");
  let one_at = most
    .iter()
    .position(|hub| hub["id"] == "fn:hub::one")
    .unwrap_or_else(|| panic!("fn:hub::one missing from most_called: {body}"));
  assert!(one_at > 0, "{body}");

  let (status, body) = http_get(&viz.url, "/api/route?id=route:viz");
  assert_eq!(status, 200, "{body}");
  assert!(body.contains("route:viz"), "{body}");
  assert!(body.contains("table:public.viz"), "{body}");

  let (status, body) = http_get(&viz.url, "/api/coverage");
  assert_eq!(status, 200, "{body}");
  let coverage: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert!(
    coverage.get("holes").and_then(Value::as_array).is_some(),
    "{body}"
  );

  let (status, body) = http_get(&viz.url, "/api/boundaries?id=pkg:pg");
  assert_eq!(status, 200, "{body}");
  let boundaries: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert!(boundaries.get("imported_by").is_some(), "{body}");
  assert!(boundaries.get("imports").is_some(), "{body}");

  let (status, body) = http_get(&viz.url, "/api/blast?id=table:public.viz");
  assert_eq!(status, 200, "{body}");
  assert!(body.contains("fn:viz::read_rows"), "{body}");
  assert!(body.contains("route:viz"), "{body}");
  assert!(body.contains("advisory"), "{body}");

  drop(viz);
  cleanup_work_dir(&work);
}

fn init_of(html: &str) -> Value {
  let marker = "id=\"ctxspan-init\"";
  let at = html
    .find(marker)
    .unwrap_or_else(|| panic!("no ctxspan-init marker in page"));
  let rest = &html[at..];
  let start = rest.find('>').expect("init opener") + 1;
  let end = rest[start..].find("</script>").expect("init closer") + start;
  serde_json::from_str(&rest[start..end])
    .unwrap_or_else(|err| panic!("init is not JSON: {err}: {}", &rest[start..end]))
}

#[test]
fn visualize_impact_overlay_endpoint() {
  let work = isolated_work_dir("visualize-impact");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, body) = http_get(&viz.url, "/api/impact?files=src/http.rs");
  assert_eq!(status, 200, "{body}");
  let impact: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(impact["schema"], "ctxspan.impact.v1", "{body}");
  let changed = impact["changed"]
    .as_array()
    .unwrap_or_else(|| panic!("changed missing: {body}"));
  assert!(
    changed.iter().any(|node| node["id"] == "route:viz"),
    "{body}"
  );
  let affected = impact["affected"]
    .as_array()
    .unwrap_or_else(|| panic!("affected missing: {body}"));
  assert!(
    affected
      .iter()
      .any(|target| target["node"]["id"] == "table:public.viz"),
    "{body}"
  );
  assert!(
    affected
      .iter()
      .any(|target| target["node"]["id"] == "column:public.viz.id"),
    "{body}"
  );
  assert!(impact.get("summary").is_some(), "{body}");
  assert!(
    !impact["advisory"].as_str().unwrap_or("").is_empty(),
    "{body}"
  );
  assert!(!body.contains("\"safe\""), "{body}");
  assert!(!body.contains("безопасно"), "{body}");

  let (status, _) = http_get(&viz.url, "/api/impact?files=src/http.rs&depth=6");
  assert_eq!(status, 400);

  let many: Vec<String> = (0..501).map(|i| format!("src/f{i}.ts")).collect();
  let (status, _) = http_get(&viz.url, &format!("/api/impact?files={}", many.join(",")));
  assert_eq!(status, 400);

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_impact_limit_and_unmatched() {
  let work = isolated_work_dir("visualize-impact-limit");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, body) = http_get(&viz.url, "/api/impact?files=src/http.rs&limit=1");
  assert_eq!(status, 200, "{body}");
  let impact: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(impact["summary"]["partial"], true, "{body}");
  assert!(
    impact["summary"]["omitted_by_limit"].as_u64().unwrap_or(0) > 0,
    "{body}"
  );

  let (status, body) = http_get(&viz.url, "/api/impact?files=src/nope.ts");
  assert_eq!(status, 200, "{body}");
  let impact: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  let unmatched = impact["unmatched_files"]
    .as_array()
    .unwrap_or_else(|| panic!("unmatched_files missing: {body}"));
  assert!(unmatched.iter().any(|path| path == "src/nope.ts"), "{body}");

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_path_endpoint() {
  let work = isolated_work_dir("visualize-path");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, body) = http_get(&viz.url, "/api/path?from=route:viz&to=column:public.viz.id");
  assert_eq!(status, 200, "{body}");
  let path: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(path["status"], "ok", "{body}");
  assert_eq!(path["hops"], 2, "{body}");
  let kinds: Vec<&str> = path["edges"]
    .as_array()
    .unwrap_or_else(|| panic!("edges missing: {body}"))
    .iter()
    .filter_map(|edge| edge["kind"].as_str())
    .collect();
  assert_eq!(kinds, ["HANDLES", "WRITES"], "{body}");
  let ids: Vec<&str> = path["nodes"]
    .as_array()
    .unwrap_or_else(|| panic!("nodes missing: {body}"))
    .iter()
    .filter_map(|node| node["id"].as_str())
    .collect();
  assert_eq!(
    ids,
    ["route:viz", "fn:viz::read_rows", "column:public.viz.id"]
  );

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_path_reverse_and_missing() {
  let work = isolated_work_dir("visualize-path-reverse");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, body) = http_get(
    &viz.url,
    "/api/path?from=column:public.viz.id&to=route:viz&direction=in",
  );
  assert_eq!(status, 200, "{body}");
  let path: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(path["status"], "ok", "{body}");
  assert_eq!(path["direction"], "in", "{body}");
  let kinds: Vec<&str> = path["edges"]
    .as_array()
    .unwrap_or_else(|| panic!("edges missing: {body}"))
    .iter()
    .filter_map(|edge| edge["kind"].as_str())
    .collect();
  assert_eq!(kinds, ["WRITES", "HANDLES"], "{body}");
  assert_eq!(
    path["edges"][1]["src"], "route:viz",
    "edges keep the real direction: {body}"
  );
  assert_eq!(path["edges"][1]["dst"], "fn:viz::read_rows", "{body}");
  let reverse_ids: Vec<&str> = path["nodes"]
    .as_array()
    .unwrap_or_else(|| panic!("nodes missing: {body}"))
    .iter()
    .filter_map(|node| node["id"].as_str())
    .collect();
  assert_eq!(
    reverse_ids.first().copied(),
    Some("column:public.viz.id"),
    "chain starts at `from` for `in`: {body}"
  );
  assert_eq!(reverse_ids.last().copied(), Some("route:viz"), "{body}");

  // `both` can follow reverse edges; nodes must still be ordered from→to
  // even though the stored edges point the other way.
  let (status, body) = http_get(
    &viz.url,
    "/api/path?from=column:public.viz.id&to=route:viz&direction=both",
  );
  assert_eq!(status, 200, "{body}");
  let both: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(both["status"], "ok", "{body}");
  assert_eq!(both["direction"], "both", "{body}");
  let both_ids: Vec<&str> = both["nodes"]
    .as_array()
    .unwrap_or_else(|| panic!("nodes missing: {body}"))
    .iter()
    .filter_map(|node| node["id"].as_str())
    .collect();
  assert_eq!(
    both_ids.first().copied(),
    Some("column:public.viz.id"),
    "{body}"
  );
  assert_eq!(both_ids.last().copied(), Some("route:viz"), "{body}");
  assert_eq!(
    both["edges"].as_array().map(Vec::len),
    both["hops"].as_u64().map(|hops| hops as usize),
    "one edge per hop: {body}"
  );

  let (status, body) = http_get(&viz.url, "/api/path?from=nope&to=route:viz");
  assert_eq!(status, 200, "{body}");
  let missing: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(missing["status"], "not_found", "{body}");
  assert_eq!(missing["reason"], "missing_node", "{body}");
  assert!(
    !missing["next_step"].as_str().unwrap_or("").is_empty(),
    "{body}"
  );
  assert!(!body.contains("\"safe\""), "{body}");
  assert!(!body.contains("безопасно"), "{body}");

  let (status, _) = http_get(
    &viz.url,
    "/api/path?from=route:viz&to=column:public.viz.id&max_hops=13",
  );
  assert_eq!(status, 400);

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_callers_two_hops() {
  let work = isolated_work_dir("visualize-callers-hops");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, body) = http_get(&viz.url, "/api/callers?id=fn:hub::many&depth=2");
  assert_eq!(status, 200, "{body}");
  let callers: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(callers["depth"], 2, "{body}");
  assert!(
    callers["callers"]
      .as_array()
      .map(|list| !list.is_empty())
      .unwrap_or(false),
    "direct callers stay in `callers`: {body}"
  );
  let nodes: Vec<&str> = callers["nodes"]
    .as_array()
    .unwrap_or_else(|| panic!("nodes missing: {body}"))
    .iter()
    .filter_map(|node| node["id"].as_str())
    .collect();
  assert!(nodes.contains(&"fn:hub::a"), "{body}");
  assert!(nodes.contains(&"fn:viz::top"), "two hops: {body}");
  assert!(nodes.contains(&"fn:hub::many"), "{body}");

  let (status, _) = http_get(&viz.url, "/api/callers?id=fn:hub::many&depth=3");
  assert_eq!(status, 400);
  let (status, _) = http_get(&viz.url, "/api/callers?id=");
  assert_eq!(status, 400);
  let (status, _) = http_get(&viz.url, "/api/callers?id=%20%20");
  assert_eq!(status, 400);

  let (status, body) = http_get(&viz.url, "/api/callers?id=fn:hub::many");
  assert_eq!(status, 200, "{body}");
  let old: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(old["depth"], 1, "{body}");
  assert!(old.get("callers").is_some(), "{body}");

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_embedded_state() {
  let work = isolated_work_dir("visualize-embedded");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn_args(
    &work,
    &[
      "--files",
      "src/http.rs",
      "--from",
      "route:viz",
      "--to",
      "column:public.viz.id",
    ],
  );
  let (status, body) = http_get(&viz.url, "/");
  assert_eq!(status, 200, "GET / failed");
  let init = init_of(&body);
  assert_eq!(init["schema"], "ctxspan.visualize.v1", "{body}");
  assert!(
    init["impact"]["changed"]
      .as_array()
      .map(|list| !list.is_empty())
      .unwrap_or(false),
    "{body}"
  );
  assert_eq!(init["path"]["status"], "ok", "{body}");
  assert_eq!(init["path"]["hops"], 2, "{body}");
  assert_eq!(init["combined"], true, "combined impact+path flag: {body}");
  assert!(body.contains("id=\"overlay-legend\""), "legend marker");
  assert!(body.contains("data-tab=\"impact\""), "impact tab marker");
  assert!(body.contains("id=\"ctxspan-init\""), "init marker");
  assert!(body.len() < 512 * 1024, "page is {} bytes", body.len());
  assert!(
    init.to_string().len() < 256 * 1024,
    "init is {} bytes",
    init.to_string().len()
  );

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_combined_path_merge_guard() {
  let work = isolated_work_dir("visualize-combined-guard");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  // Reverse chain (`both`) mirrors the browser regression repro: the path row
  // must not move unrelated impact nodes or let `fit` collapse the picture.
  let viz = VisualizeProcess::spawn_args(
    &work,
    &[
      "--files",
      "src/http.rs",
      "--from",
      "column:public.viz.id",
      "--to",
      "route:viz",
      "--direction",
      "both",
    ],
  );
  let (status, body) = http_get(&viz.url, "/");
  assert_eq!(status, 200, "GET / failed");
  let init = init_of(&body);
  assert_eq!(init["combined"], true, "{body}");
  assert_eq!(init["path"]["status"], "ok", "{body}");
  assert_eq!(init["path"]["direction"], "both", "{body}");
  assert_eq!(init["path"]["hops"], 2, "{body}");
  let ids: Vec<&str> = init["path"]["nodes"]
    .as_array()
    .unwrap_or_else(|| panic!("path.nodes missing: {body}"))
    .iter()
    .filter_map(|node| node["id"].as_str())
    .collect();
  assert_eq!(
    ids,
    ["column:public.viz.id", "fn:viz::read_rows", "route:viz"],
    "chain order must follow hops, not edge direction: {body}"
  );

  // Geometry is browser-only, but these guards fail if the merge starts
  // repositioning non-path nodes again or drops the zoom clamp.
  assert!(
    body.contains("function computePathRow"),
    "row helper missing"
  );
  assert!(body.contains("function fitMergedPath"), "fit guard missing");
  assert!(
    body.contains("pathNodes.union"),
    "fit must target path nodes"
  );
  assert!(
    !body.contains("leftovers"),
    "merge must not relocate unrelated impact nodes"
  );

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_impact_json_file() {
  let work = isolated_work_dir("visualize-impact-json");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let saved = work.join("impact.json");
  std::fs::write(
    &saved,
    r#"{"schema":"ctxspan.impact.v1","changed":[{"id":"fn:viz::read_rows","kind":"fn"}],"affected":[],"query":{"files":["src/http.rs"],"depth":3,"limit":50,"include_tests":false}}"#,
  )
  .expect("write impact json");

  let viz = VisualizeProcess::spawn_args(&work, &["--impact", "impact.json"]);
  let (status, body) = http_get(&viz.url, "/");
  assert_eq!(status, 200);
  let init = init_of(&body);
  assert_eq!(init["impact"]["schema"], "ctxspan.impact.v1", "{body}");
  assert_eq!(init["impact"]["changed"][0]["id"], "fn:viz::read_rows");

  drop(viz);

  let broken = work.join("broken.json");
  std::fs::write(&broken, "{not json").expect("write broken json");
  ctxspan_cmd(&work)
    .args(["visualize", "--impact", "broken.json", "--no-open"])
    .assert()
    .failure()
    .code(1)
    .stderr(predicate::str::contains("--impact"));

  ctxspan_cmd(&work)
    .args(["visualize", "--impact", "missing.json", "--no-open"])
    .assert()
    .failure()
    .code(1);

  cleanup_work_dir(&work);
}

#[test]
fn visualize_flag_conflicts() {
  let work = isolated_work_dir("visualize-flags");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  ctxspan_cmd(&work)
    .args([
      "visualize",
      "--impact",
      "f.json",
      "--files",
      "a",
      "--no-open",
    ])
    .assert()
    .failure()
    .code(2);
  ctxspan_cmd(&work)
    .args(["visualize", "--from", "a", "--no-open"])
    .assert()
    .failure()
    .code(2);
  ctxspan_cmd(&work)
    .args(["visualize", "--depth", "6", "--no-open"])
    .assert()
    .failure()
    .code(2);
  ctxspan_cmd(&work)
    .args(["visualize", "--limit", "3", "--no-open"])
    .assert()
    .failure()
    .code(2);
  ctxspan_cmd(&work)
    .args(["visualize", "--callers-depth", "2", "--no-open"])
    .assert()
    .failure()
    .code(2);
  ctxspan_cmd(&work)
    .args(["visualize", "--to", "a", "--no-open"])
    .assert()
    .failure()
    .code(2);

  cleanup_work_dir(&work);
}

fn git_available() -> bool {
  std::process::Command::new("git")
    .arg("--version")
    .output()
    .map(|output| output.status.success())
    .unwrap_or(false)
}

fn run_git(work: &std::path::Path, args: &[&str]) -> bool {
  std::process::Command::new("git")
    .args(args)
    .current_dir(work)
    .status()
    .map(|status| status.success())
    .unwrap_or(false)
}

#[test]
fn visualize_working_tree_git() {
  if !git_available() {
    return;
  }
  let work = isolated_work_dir("visualize-working-tree");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);
  std::fs::create_dir_all(work.join("src")).expect("mkdir src");
  let tracked = work.join("src").join("http.rs");
  std::fs::write(&tracked, "fn http() -> u8 { 1 }\n").expect("write tracked file");
  assert!(run_git(&work, &["init", "-q"]), "git init");
  assert!(run_git(&work, &["add", "src/http.rs"]), "git add");
  assert!(
    run_git(
      &work,
      &[
        "-c",
        "user.email=test@example.com",
        "-c",
        "user.name=test",
        "commit",
        "-q",
        "-m",
        "init",
      ]
    ),
    "git commit"
  );
  std::fs::write(&tracked, "fn http() -> u8 { 2 }\n").expect("modify tracked file");

  let viz = VisualizeProcess::spawn_args(&work, &["--working-tree"]);
  let (status, body) = http_get(&viz.url, "/");
  assert_eq!(status, 200);
  let init = init_of(&body);
  assert_eq!(init["impact"]["schema"], "ctxspan.impact.v1", "{body}");
  assert!(
    init["impact"]["query"]["sources"]
      .as_array()
      .map(|sources| sources.iter().any(|source| source == "working_tree"))
      .unwrap_or(false),
    "{body}"
  );
  assert!(
    init["impact"]["changed"]
      .as_array()
      .map(|changed| !changed.is_empty())
      .unwrap_or(false),
    "working tree change is not highlighted: {body}"
  );

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_page_has_no_network_refs() {
  let work = isolated_work_dir("visualize-no-network");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, html) = http_get(&viz.url, "/");
  assert_eq!(status, 200);
  let (status, css) = http_get(&viz.url, "/visualize.css");
  assert_eq!(status, 200);
  for text in [&html, &css] {
    assert!(!text.contains("src=\"http"), "external script in page");
    assert!(!text.contains("href=\"http"), "external stylesheet in page");
    assert!(!text.contains("@import"), "CSS @import");
    assert!(!text.contains("url(http"), "CSS url(http…)");
    assert!(!text.contains("//cdn"), "CDN reference");
    assert!(!text.contains("fonts.googleapis"), "remote fonts");
  }
  assert!(html.contains("src=\"/cytoscape.min.js\""), "local JS");
  assert!(html.contains("href=\"/visualize.css\""), "local CSS");

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_page_size_bound() {
  let work = isolated_work_dir("visualize-size");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, html) = http_get(&viz.url, "/");
  assert_eq!(status, 200);
  assert!(html.len() < 512 * 1024, "page is {} bytes", html.len());
  let init = init_of(&html);
  assert!(
    init.to_string().len() < 256 * 1024,
    "init is {} bytes",
    init.to_string().len()
  );

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn path_golden() {
  let work = isolated_work_dir("visualize-path-golden");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, body) = http_get(&viz.url, "/api/path?from=route:viz&to=column:public.viz.id");
  assert_eq!(status, 200, "{body}");
  let mut path: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  // Freshness is per-run and not part of the path contract.
  if let Some(object) = path.as_object_mut() {
    object.remove("stale");
    object.remove("stale_reason");
    object.remove("index_age_seconds");
  }

  let golden_path = common::repo_root().join("fixtures/golden/v0.10-visualize-path.json");
  if std::env::var("UPDATE_VISUALIZE_GOLDEN").as_deref() == Ok("1") {
    let pretty = serde_json::to_string_pretty(&path).expect("pretty JSON");
    std::fs::write(&golden_path, pretty + "\n").expect("write golden");
    return;
  }
  let golden_text = std::fs::read_to_string(&golden_path)
    .unwrap_or_else(|err| panic!("read {}: {err}", golden_path.display()));
  let golden: Value =
    serde_json::from_str(&golden_text).unwrap_or_else(|err| panic!("golden JSON: {err}"));
  assert_eq!(path, golden, "{}", golden_path.display());

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_explain_endpoint() {
  let work = isolated_work_dir("visualize-explain");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, body) = http_get(&viz.url, "/api/explain?id=fn:hub::a");
  assert_eq!(status, 200, "{body}");
  let explain: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(explain["status"], "ok", "{body}");
  assert_eq!(explain["resolved_id"], "fn:hub::a", "{body}");
  let incoming = explain["incoming"]
    .as_array()
    .unwrap_or_else(|| panic!("incoming missing: {body}"));
  assert!(
    incoming.iter().any(|edge| edge["edge_kind"] == "CALLS"),
    "the caller edge is reported: {body}"
  );
  assert!(
    incoming
      .iter()
      .all(|edge| !edge["why"].as_str().unwrap_or("").is_empty()),
    "every edge carries a `why` phrase: {body}"
  );
  let extractors = explain["extractors"]
    .as_array()
    .unwrap_or_else(|| panic!("extractors missing: {body}"));
  assert!(!extractors.is_empty(), "{body}");
  assert!(
    extractors.iter().any(|note| {
      note["doc"]
        .as_str()
        .map(|doc| doc.starts_with("docs/EXTRACTORS.md"))
        .unwrap_or(false)
        && note["limitations"]
          .as_array()
          .map(|lines| !lines.is_empty())
          .unwrap_or(false)
    }),
    "the extractor docs and blind spots are copied verbatim: {body}"
  );

  let (status, body) = http_get(&viz.url, "/api/explain?id=nope");
  assert_eq!(status, 200, "{body}");
  let missing: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(missing["status"], "not_found", "{body}");

  let (status, _) = http_get(&viz.url, "/api/explain?id=fn:hub::a&limit=0");
  assert_eq!(status, 400);
  let (status, _) = http_get(&viz.url, "/api/explain?id=fn:hub::a&limit=501");
  assert_eq!(status, 400);
  let (status, _) = http_get(&viz.url, "/api/explain?id=");
  assert_eq!(status, 400);

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_callers_tree_depth_three() {
  let work = isolated_work_dir("visualize-callers-tree");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, body) = http_get(&viz.url, "/api/callers-tree?id=fn:hub::many&depth=3");
  assert_eq!(status, 200, "{body}");
  let tree: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(tree["depth"], 3, "{body}");
  assert!(tree.get("note").is_some(), "{body}");
  let nodes: Vec<&str> = tree["nodes"]
    .as_array()
    .unwrap_or_else(|| panic!("nodes missing: {body}"))
    .iter()
    .filter_map(|node| node["id"].as_str())
    .collect();
  assert!(nodes.contains(&"fn:viz::top"), "three hops: {body}");

  // The additive endpoint must not widen the existing `/api/callers` bound.
  let (status, _) = http_get(&viz.url, "/api/callers?id=fn:hub::many&depth=3");
  assert_eq!(status, 400);
  let (status, _) = http_get(&viz.url, "/api/callers-tree?id=fn:hub::many&depth=4");
  assert_eq!(status, 400);
  let (status, _) = http_get(&viz.url, "/api/callers-tree?id=fn:hub::many&limit=0");
  assert_eq!(status, 400);
  let (status, _) = http_get(&viz.url, "/api/callers-tree?id=");
  assert_eq!(status, 400);

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_cycles_limit_and_coverage_test_policy() {
  let work = isolated_work_dir("visualize-p1-insight");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_cycle_graph(&work);
  write_test_hole(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, body) = http_get(&viz.url, "/api/cycles?kind=CALLS&limit=1");
  assert_eq!(status, 200, "{body}");
  let cycles: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(
    cycles["cycles"].as_array().map(Vec::len),
    Some(1),
    "the limit caps the page: {body}"
  );

  let (status, _) = http_get(&viz.url, "/api/cycles?kind=CALLS&limit=0");
  assert_eq!(status, 400);
  let (status, _) = http_get(&viz.url, "/api/cycles?kind=CALLS&limit=501");
  assert_eq!(status, 400);

  let (status, body) = http_get(&viz.url, "/api/coverage");
  assert_eq!(status, 200, "{body}");
  let hidden: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert!(
    hidden["summary"]["test_holes_excluded"]
      .as_u64()
      .unwrap_or(0)
      >= 1,
    "the default policy counts the excluded test hole: {body}"
  );
  assert!(
    !body.contains("route:viz_spec"),
    "test holes are hidden by default: {body}"
  );

  let (status, body) = http_get(&viz.url, "/api/coverage?include_tests=1");
  assert_eq!(status, 200, "{body}");
  let shown: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(
    shown["summary"]["test_holes_excluded"]
      .as_u64()
      .unwrap_or(0),
    0,
    "the additive flag returns the test hole: {body}"
  );
  assert!(body.contains("route:viz_spec"), "{body}");

  let (status, body) = http_get(&viz.url, "/api/kinds?kinds=pkg,crate,mod&limit=10");
  assert_eq!(status, 200, "{body}");
  let kinds: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  let ids: Vec<&str> = kinds["nodes"]
    .as_array()
    .unwrap_or_else(|| panic!("nodes missing: {body}"))
    .iter()
    .filter_map(|node| node["id"].as_str())
    .collect();
  assert!(ids.contains(&"pkg:pg"), "{body}");
  assert!(ids.contains(&"crate:viz"), "{body}");
  assert!(ids.contains(&"mod:src/viz"), "{body}");

  // Only the discovery kinds are accepted, and the cap is bounded.
  let (status, _) = http_get(&viz.url, "/api/kinds?kinds=fn&limit=10");
  assert_eq!(status, 400);
  let (status, _) = http_get(&viz.url, "/api/kinds?kinds=pkg&limit=0");
  assert_eq!(status, 400);
  let (status, _) = http_get(&viz.url, "/api/kinds?limit=10");
  assert_eq!(status, 400);

  // Discovery has its own ceiling (2000): a repository with 404 `gql` ids
  // must fit, while the walk endpoints keep `MAX_IMPACT_LIMIT` (500).
  let (status, _) = http_get(&viz.url, "/api/kinds?kinds=gql&limit=2000");
  assert_eq!(status, 200);
  let (status, _) = http_get(&viz.url, "/api/kinds?kinds=gql&limit=2001");
  assert_eq!(status, 400);
  let (status, _) = http_get(&viz.url, "/api/explain?id=pkg:pg&limit=2000");
  assert_eq!(status, 400);

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_p1_page_markers() {
  let work = isolated_work_dir("visualize-p1-page");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, html) = http_get(&viz.url, "/");
  assert_eq!(status, 200, "GET / failed");
  for marker in [
    "id=\"search-suggest\"",
    "id=\"export-menu\"",
    "id=\"crumbs\"",
    "id=\"impact-toolbar\"",
    "id=\"impact-sort\"",
    "id=\"impact-kind\"",
    "id=\"impact-file-filter\"",
    "id=\"impact-progress\"",
    "id=\"impact-hide-reviewed\"",
    "id=\"impact-note\"",
    "class=\"target-list\"",
    "id=\"hubs-query\"",
    "id=\"cycles-hide-recursive\"",
    "id=\"cycles-min-length\"",
    "id=\"cycles-more\"",
    "id=\"holes-kind\"",
    "id=\"holes-hide-tests\"",
    "id=\"holes-counts\"",
    "id=\"path-text\"",
    "id=\"card-why\"",
    "id=\"copy-id\"",
    "id=\"callers-more\"",
    "id=\"print-report\"",
    "id=\"boundary-suggest\"",
    "id=\"route-suggest\"",
  ] {
    assert!(html.contains(marker), "P1 page marker missing: {marker}");
  }
  assert!(
    html.contains("function renderImpactList") && html.contains("function applyImpactFilters"),
    "the grouped impact list helpers are missing"
  );
  assert!(
    html.contains("function renderCallerChain") && html.contains("/api/callers-tree"),
    "the textual caller chain is missing"
  );
  assert!(
    html.contains("function renderPathText"),
    "the textual path chain is missing"
  );
  assert!(
    html.contains("function exportSvg") && html.contains("function exportMarkdown"),
    "the export helpers are missing"
  );
  assert!(
    html.contains("function scheduleSuggest") && html.contains("function attachFieldSuggest"),
    "the discovery helpers are missing"
  );
  assert!(
    html.contains("/api/kinds") && html.contains("/api/explain"),
    "the discovery and explanation endpoints are not wired"
  );
  assert!(
    html.contains("function prefillRoutePath") && html.contains("все дыры в тестах/фикстурах"),
    "the P1 defect fixes are missing"
  );
  assert!(
    html.contains("id=\"route-count\"")
      && html.contains("function renderRouteSuggestions")
      && html.contains("function routeSuggestGroup")
      && html.contains("gql:Query.")
      && html.contains("loadDiscoveryKinds([\"gql\"], 2000)")
      && html.contains("var ROUTE_GROUPS = [")
      && html.contains("[\"route\", \"Маршруты\"]")
      && html.contains("[\"subscription\", \"Subscription\"]"),
    "the gql discovery list is capped below the operation count again"
  );
  assert!(
    html.contains("function isRootGqlNode")
      && html.contains("function rootsFirst")
      && html.contains("rootsFirst(grouped[pair[0]] || [])")
      && html.contains("function routeGroupHeader")
      && !html.contains("grouped[key] || []).slice(0, 6)"),
    "the operation list must show every id, roots before nested fields"
  );
  let (status, css) = http_get(&viz.url, "/visualize.css");
  assert_eq!(status, 200);
  assert!(
    css.contains("clamp(360px, 32vw, 560px)"),
    "sidebar is not widened"
  );
  assert!(css.contains("right: 0"), "export menu is not right aligned");
  assert!(
    css.contains("#route-suggest { max-height: 42vh; }")
      && css.contains("#route-suggest .row.nested"),
    "the complete operation list is not scrollable / nested rows are not marked"
  );
  assert!(
    css.contains("max-width: calc(100vw - 16px)"),
    "export menu width is unbounded"
  );
  assert!(
    css.contains("target-where"),
    "the compact one-line target meta is missing"
  );
  assert!(
    !css.contains("check head sev meta"),
    "the 4-column target row is back"
  );
  assert!(html.len() < 512 * 1024, "page is {} bytes", html.len());
  assert!(!html.contains("src=\"http"), "external script in page");
  assert!(!html.contains("href=\"http"), "external stylesheet in page");

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_init_reports_change_source() {
  let work = isolated_work_dir("visualize-source");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn_args(&work, &["--files", "src/http.rs"]);
  let (status, body) = http_get(&viz.url, "/");
  assert_eq!(status, 200, "GET / failed");
  let init = init_of(&body);
  assert_eq!(init["source"]["sources"][0], "files", "{body}");
  assert_eq!(init["source"]["staged"], false, "{body}");
  assert_eq!(init["source"]["working_tree"], false, "{body}");
  assert!(init["source"]["ref"].is_null(), "{body}");

  drop(viz);
  cleanup_work_dir(&work);
}

fn write_test_hole(work: &std::path::Path) {
  let db = work.join(".ctxspan").join("graph.db");
  let mut store = GraphStore::open(&db).expect("open graph.db");
  let result = ExtractResult {
    nodes: vec![
      Node {
        id: "route:viz_spec".to_owned(),
        kind: "route".to_owned(),
        name: Some("GET /spec".to_owned()),
        path: Some("tests/viz_spec.rs".to_owned()),
        line: Some(2),
      },
      Node {
        id: "pkg:pg".to_owned(),
        kind: "pkg".to_owned(),
        name: Some("pg".to_owned()),
        path: None,
        line: None,
      },
      Node {
        id: "crate:viz".to_owned(),
        kind: "crate".to_owned(),
        name: Some("viz".to_owned()),
        path: None,
        line: None,
      },
      Node {
        id: "mod:src/viz".to_owned(),
        kind: "mod".to_owned(),
        name: Some("viz".to_owned()),
        path: Some("src/viz.rs".to_owned()),
        line: None,
      },
    ],
    edges: Vec::new(),
  };
  store
    .upsert_graph(&result, "test")
    .expect("upsert test hole");
}

fn write_slice_graph(work: &std::path::Path) {
  let db = work.join(".ctxspan").join("graph.db");
  let mut store = GraphStore::open(&db).expect("open graph.db");
  let result = ExtractResult {
    nodes: vec![
      Node {
        id: "fn:hub::many".to_owned(),
        kind: "fn".to_owned(),
        name: Some("hub_many".to_owned()),
        path: Some("src/hub.rs".to_owned()),
        line: Some(3),
      },
      Node {
        id: "fn:hub::one".to_owned(),
        kind: "fn".to_owned(),
        name: Some("hub_one".to_owned()),
        path: Some("src/hub.rs".to_owned()),
        line: Some(10),
      },
      Node {
        id: "fn:hub::a".to_owned(),
        kind: "fn".to_owned(),
        name: Some("hub_a".to_owned()),
        path: Some("src/hub.rs".to_owned()),
        line: Some(20),
      },
      Node {
        id: "fn:hub::b".to_owned(),
        kind: "fn".to_owned(),
        name: Some("hub_b".to_owned()),
        path: Some("src/hub.rs".to_owned()),
        line: Some(30),
      },
      Node {
        id: "fn:hub::c".to_owned(),
        kind: "fn".to_owned(),
        name: Some("hub_c".to_owned()),
        path: Some("src/hub.rs".to_owned()),
        line: Some(40),
      },
      Node {
        id: "fn:hub::d".to_owned(),
        kind: "fn".to_owned(),
        name: Some("hub_d".to_owned()),
        path: Some("src/hub.rs".to_owned()),
        line: Some(50),
      },
      Node {
        id: "route:viz".to_owned(),
        kind: "route".to_owned(),
        name: Some("GET /viz".to_owned()),
        path: Some("src/http.rs".to_owned()),
        line: Some(8),
      },
      Node {
        id: "fn:viz::read_rows".to_owned(),
        kind: "fn".to_owned(),
        name: Some("read_rows".to_owned()),
        path: Some("src/http.rs".to_owned()),
        line: Some(14),
      },
      Node {
        id: "column:public.viz.id".to_owned(),
        kind: "column".to_owned(),
        name: Some("id".to_owned()),
        path: Some("db/schema.sql".to_owned()),
        line: Some(3),
      },
      Node {
        id: "table:public.viz".to_owned(),
        kind: "table".to_owned(),
        name: Some("viz".to_owned()),
        path: Some("db/schema.sql".to_owned()),
        line: Some(2),
      },
      Node {
        id: "fn:viz::top".to_owned(),
        kind: "fn".to_owned(),
        name: Some("viz_top".to_owned()),
        path: Some("src/app.rs".to_owned()),
        line: Some(5),
      },
    ],
    edges: vec![
      Edge::new("fn:hub::a", "fn:hub::many", "CALLS", 1.0),
      Edge::new("fn:hub::b", "fn:hub::many", "CALLS", 1.0),
      Edge::new("fn:hub::c", "fn:hub::many", "CALLS", 1.0),
      Edge::new("fn:hub::d", "fn:hub::one", "CALLS", 1.0),
      Edge::new("route:viz", "fn:viz::read_rows", "HANDLES", 1.0),
      Edge::new("fn:viz::read_rows", "table:public.viz", "READS", 1.0),
      Edge::new("fn:viz::read_rows", "column:public.viz.id", "WRITES", 1.0),
      Edge::new("fn:viz::top", "fn:hub::a", "CALLS", 1.0),
    ],
  };
  store.upsert_graph(&result, "test").expect("upsert slice");
}

fn write_cycle_graph(work: &std::path::Path) {
  let db = work.join(".ctxspan").join("graph.db");
  let mut store = GraphStore::open(&db).expect("open graph.db");
  let result = ExtractResult {
    nodes: vec![
      Node {
        id: "fn:viz::alpha".to_owned(),
        kind: "fn".to_owned(),
        name: Some("viz_alpha".to_owned()),
        path: Some("src/viz.rs".to_owned()),
        line: Some(4),
      },
      Node {
        id: "fn:viz::beta".to_owned(),
        kind: "fn".to_owned(),
        name: Some("viz_beta".to_owned()),
        path: Some("src/viz.rs".to_owned()),
        line: Some(11),
      },
    ],
    edges: vec![
      Edge::new("fn:viz::alpha", "fn:viz::beta", "CALLS", 1.0),
      Edge::new("fn:viz::beta", "fn:viz::alpha", "CALLS", 1.0),
    ],
  };
  store.upsert_graph(&result, "test").expect("upsert cycle");
}

#[test]
fn visualize_p2_page_markers() {
  let work = isolated_work_dir("visualize-p2-page");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, html) = http_get(&viz.url, "/");
  assert_eq!(status, 200, "GET / failed");
  for marker in [
    "class=\"skip-link\"",
    "id=\"live\"",
    "aria-live=\"polite\"",
    "id=\"theme\"",
    "id=\"shortcuts\"",
    "id=\"legend-help\"",
    "id=\"repo-chips\"",
    "id=\"repo-id\"",
    "id=\"task\"",
    "id=\"task-cancel\"",
    "id=\"speed\"",
    "id=\"speed-text\"",
    "id=\"onboarding\"",
    "id=\"onb-impact\"",
    "id=\"onb-callers\"",
    "id=\"onb-holes\"",
    "id=\"onb-demo\"",
    "id=\"onb-dismiss\"",
    "id=\"handoff\"",
    "id=\"handoff-task\"",
    "id=\"handoff-help\"",
    "id=\"copy-question\"",
    "id=\"affected-mode\"",
    "id=\"affected-diff\"",
    "id=\"blast-origin\"",
    "id=\"walk-limit\"",
    "id=\"omitted-more\"",
    "id=\"cross-note\"",
    "id=\"callers-load-more\"",
    "id=\"callers-omitted\"",
    "id=\"impact-load-more\"",
    "id=\"reset-view\"",
    "id=\"banner-text\"",
    "id=\"banner-details\"",
    "id=\"banner-raw\"",
  ] {
    assert!(html.contains(marker), "P2 page marker missing: {marker}");
  }
  for helper in [
    "function initTheme",
    "function applyCytoscapeTheme",
    "function requestJson",
    "function beginTask",
    "function cancelAllTasks",
    "function updateTaskBar",
    "function viewKey",
    "function saveViewState",
    "function restoreSavedView",
    "function resetViewState",
    "function onboardingDismissed",
    "function paintCallersOmitted",
    "function handoffPrompt",
    "function renderHandoff",
    "function blastTargets",
    "function renderBlast",
    "function renderRepoChips",
    "function addCrossRepoLinks",
    "function loadMoreWalk",
    "function loadMoreImpact",
    "function loadMoreBlast",
    "function loadMoreCallers",
    "function paintHeaderStats",
    "function staleSummary",
    "function sourceLabelRu",
    "function workspaceStatusRu",
  ] {
    assert!(html.contains(helper), "P2 helper missing: {helper}");
  }
  assert!(
    html.contains("id=\"diag-tabs\" class=\"diag-tabs\" open")
      && html.contains("if (diagActive) diag.open = true;")
      && !html.contains("diag.open = diagActive")
      && !html.contains("DIAG_TABS.indexOf(active.dataset.tab)"),
    "the diagnostics disclosure is open by default, is not closed by the overview tabs, and can always be collapsed"
  );
  assert!(
    html.contains("var activeTasks = new Map()")
      && html.contains("beginTask(key, label)")
      && html.contains("activeTasks.get(key)"),
    "parallel requests need one task per request key"
  );
  assert!(
    html.contains("var hashSnapshot")
      && html.contains("initInProgress")
      && html.contains("applyHashState(snapshot)")
      && html.contains("if (initInProgress || historyRestoring) return;"),
    "the incoming hash must win over the saved view"
  );
  assert!(
    html.contains("loadNeighbors(hash.sel, 1, hashRoot)") && html.contains("if (id) dismissOnboarding();"),
    "a deep link to an off-canvas node must load it (repo-scoped), and any node open must dismiss onboarding"
  );
  assert!(
    html.contains(
      "node: [\"neighbors\", \"blast\", \"module\", \"module-focus\", \"modules\", \"cycle\", \"callers\", \"impact\", \"row\", \"path\", \"boundary\"]"
    ),
    "the node tab must own the route/path row canvas"
  );
  assert!(
    html.contains("loadNeighbors(node.id, 1, node.root)")
      && html.contains("loadNeighbors(item.node.id, 1, item.node.root)")
      && html.contains("loadNeighbors(hole.id, null, hole.root)")
      && html.contains("var key = (node.root || \"\") + \"\\u0000\" + node.id"),
    "workspace matches must be scoped by repo root and deduped by (root, id)"
  );
  assert!(
    html.contains("suggestState.token += 1;")
      && html.contains("if (suggestOpen) evt.stopPropagation();"),
    "a closed suggestion list must ignore late responses, and the first Esc must not clear the selection"
  );
  assert!(
    html.contains("staleSummary(meta)")
      && html.contains("sourceLabelRu(sources, ref)")
      && html.contains("return \"не найден\"")
      && html.contains("return \"файлы\""),
    "stale banner, workspace status and impact source must have Russian summaries"
  );
  assert!(
    html.contains("function paintHeaderStats") && html.contains("весь workspace"),
    "header counts must follow the repo filter"
  );
  assert!(
    html.contains("node: [\"neighbors\", \"blast\", \"module\", \"module-focus\", \"modules\", \"cycle\", \"callers\", \"impact\", \"row\", \"path\", \"boundary\"]"),
    "the node tab must own the boundary canvas"
  );
  assert!(
    html.contains("openModule(state.sel)")
      && html.contains("loadNeighbors(state.sel, 1, stateRoot)")
      && html.contains("runRoute(stateRoot)")
      && html.contains("runBoundary(stateRoot)")
      && html.contains("drawCycle(cycleIndex)"),
    "Back/Forward must rebuild the picture for the restored tab"
  );
  assert!(
    html.contains("function showMatches(matches, query, onPick)")
      && html.contains("async function runRoute(rootOverride)")
      && html.contains("async function runBoundary(rootOverride)")
      && html.contains("runRoute(picked.root || null)")
      && html.contains("runBoundary(picked.root || null)")
      && html.contains("data.status === \"ambiguous\""),
    "route/boundary must honour the candidate root and handle ambiguous"
  );
  assert!(
    html.contains("root: selectedId ? nodeRoot(selectedId) : null")
      && html.contains("savedView.root || nodeRoot(savedView.sel)")
      && html.contains("parts.push(\"root=\" + encodeURIComponent(nodeRoot(selectedId)))")
      && html.contains("var scope = rootOverride || repoFilter || nodeRoot(id) || null"),
    "the saved view, the hash and loadNeighbors must carry the repo root"
  );
  assert!(
    html.contains("root: node.root || null") && html.contains("remember(target.node);"),
    "the impact overlay and the selected target must keep the repo root"
  );
  assert!(
    html.contains("Выберите репозиторий: модули строятся в рамках одного репозитория.")
      && html.contains("Выберите репозиторий: хабы считаются в рамках одного репозитория.")
      && html.contains("modulesLoaded = false;\n    routeSuggestLoaded = false;\n    boundarySuggestLoaded = false;"),
    "all-repos modules/hubs need a hint and the caches must reset per repo"
  );
  assert!(
    html.contains("function matchedByRu")
      && html.contains("matched.textContent = matchedByRu(file.matched_by)")
      && html.contains("уточните путь или репозиторий: ")
      && html.contains("badge.textContent = sevLabel(severity || \"low\")"),
    "impact file resolution and severity labels must be Russian"
  );
  assert!(
    html.contains("if (evt.key === \"Escape\" && !box.hidden)")
      && html.contains("choose(node);")
      && html.contains("box.contains(document.activeElement)"),
    "field suggestions must support keyboard/click selection and keep the first Esc local"
  );
  assert!(
    html.contains("var total = Math.round(n / 60);")
      && !html.contains("Math.round((n % 3600) / 60)"),
    "ageLongRu must carry 60 minutes into the hour"
  );
  assert!(
    html.contains("var shortcuts = document.getElementById(\"shortcuts\");")
      && html.contains("if (shortcuts && shortcuts.open)"),
    "Esc must close the shortcuts sheet first"
  );
  assert!(
    html.contains("chip.setAttribute(\"aria-pressed\", on ? \"true\" : \"false\");")
      && html.contains("Blast не нашёл целей")
      && !html.contains("bits.push(\"не поместилось: \"")
      && html.contains("announce(\"Цикл \" + (index + 1)"),
    "hole chips, the blast empty state, the callers note and the cycles live region must reflect the state"
  );
  assert!(
    html.contains("hideEdgeLabels") && html.contains("hideNodeLabels"),
    "semantic zoom must keep node names on small zoom"
  );
  // Round 3: history forward stack, repo chip keeping the tab, blast hint,
  // hole chip state, Russian impact tokens and per-repo discovery.
  assert!(
    html.contains("var historyRestoring = false")
      && html.contains("if (initInProgress || historyRestoring) return;")
      && html.contains("historyRestoring = true;")
      && html.contains("Promise.resolve(applyNavState(evt.state || readHash())).finally")
      && html.contains("async function applyNavState(state)")
      && html.contains("await loadNeighbors(state.sel, 1, stateRoot)"),
    "a popstate restore must not push history entries and must await the redraw"
  );
  assert!(
    html.contains("async function loadNeighbors(id, depthOverride, rootOverride, keepTab)")
      && html.contains("loadNeighbors(selectedId, null, repoFilter || null, true)")
      && html.contains("applyNeighbors(data, id, keepTab)")
      && html.contains("if (!keepTab) selectTab(\"impact\")")
      && html.contains("keepTab: !!keepTab"),
    "a repo-chip switch must keep the active tab and re-scope the selection"
  );
  assert!(
    html.contains("function tabHint(name)")
      && html.contains("hint.textContent = tabHint(name);")
      && html.contains("Blast идёт от узла: целей не найдено."),
    "the empty-canvas hint must follow the blast/impact mode"
  );
  assert!(
    html.contains("function syncHoleChips")
      && html.contains("chip.dataset.kind = key")
      && html.contains("renderHoles();\n        syncHoleChips();"),
    "hole chips must stay in sync with the kind select after a click"
  );
  assert!(
    html.contains("bits.push(\"важность \" + offSev.join(\", \"))")
      && !html.contains("bits.push(\"severity \" + sev)")
      && html.contains("Цвет кольца — важность")
      && html.contains("важность: \" + sevLabel(record.severity)")
      && !html.contains(">severity</option>")
      && !html.contains("<span>Severity</span>"),
    "visible impact text must not leak English severity tokens"
  );
  assert!(
    html.contains("var scopes = [null]")
      && html.contains("if (roots.length > 1) scopes = roots")
      && html.contains(
        "withRoot(\"/api/kinds?kinds=\" + encodeURIComponent(kind) + \"&limit=\" + capped, scope)"
      ),
    "all-repos discovery must query every workspace repo"
  );
  // Round 4: a module deep link must rebuild the module picture on boot; a
  // Back into a node that was merely a neighbour of another root must redraw.
  assert!(
    html.contains("async function applyHashState(snapshot)")
      && html.contains("if (hash.tab === \"modules\")")
      && html.contains("selectTab(\"modules\", true);\n        await openModule(hash.sel);")
      && html.contains("nodes.forEach(remember);\n      var root = data.resolved_id || id;")
      && html.contains("if (hash.tab && !hashTabDone) selectTab(hash.tab);")
      && html.contains("return applyHashState(hashSnapshot);"),
    "boot must rebuild the module picture for a modules deep link and await it"
  );
  assert!(
    html.contains("var canvasAnchor = null;")
      && html.contains("canvasAnchor = rootId || null;")
      && html.contains("canvasAnchor = roots && roots.length ? roots[0] : null;")
      && html.contains("canvasMode = \"empty\";\n    canvasAnchor = null;"),
    "the canvas must remember the id its picture was drawn for"
  );
  assert!(
    html.contains("var keepPicture = canvasMode !== \"neighbors\" && canvasMode !== \"empty\";")
      && html.contains("(!nodeLike || canvasAnchor === state.sel || keepPicture)"),
    "Back must redraw when the selected node is only a neighbour of another root"
  );
  assert!(
    html.contains("fillCard(root, true);\n      selectTab(\"modules\");\n      setStatus(\"\");\n      announce("),
    "the module picture must announce its node count after it is drawn"
  );
  // Round 4b: a click inside a module/cycle picture switches the tab to node
  // but must keep the drawn canvas; route/boundary do not own those modes, so
  // switching to them still clears it.
  assert!(
    html.contains("\"module-focus\", \"modules\", \"cycle\", \"callers\"")
      && html.contains("modules: [\"modules\", \"module-focus\"]")
      && html.contains("cycles: [\"cycle\", \"loops\"]")
      && html.contains("if (!tabOwnsCanvas(name))"),
    "the node tab must own the module/cycle canvases without taking over route/boundary"
  );
  assert!(
    html.contains("maybeTimeToFirstTarget();"),
    "the initial impact must measure time-to-first-target"
  );
  assert!(
    html.contains("AbortController") && html.contains("signal: task.controller.signal"),
    "requests must be cancellable"
  );
  assert!(
    html.contains("data-theme") && html.contains("prefers-color-scheme"),
    "theme initialization is missing"
  );
  assert!(
    html.contains("role=\"tablist\"") && html.contains("ArrowRight"),
    "tab keyboard navigation is missing"
  );
  assert!(html.len() < 512 * 1024, "page is {} bytes", html.len());

  let (status, css) = http_get(&viz.url, "/visualize.css");
  assert_eq!(status, 200);
  for marker in [
    ":root[data-theme=\"dark\"]",
    "--surface:",
    "--hover:",
    ".skip-link",
    ":focus-visible",
    ".repo-chip",
    ".onboarding",
    ".handoff",
    ".mode-switch",
    ".sev-chip.is-active",
    ".diag-tabs:not([open]) .diag-row",
  ] {
    assert!(css.contains(marker), "P2 CSS marker missing: {marker}");
  }

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_meta_git_identity() {
  if !git_available() {
    return;
  }
  let work = isolated_work_dir("visualize-meta-git");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);
  std::fs::create_dir_all(work.join("src")).expect("mkdir src");
  std::fs::write(work.join("src").join("lib.rs"), "pub fn p2() {}\n").expect("write file");
  assert!(run_git(&work, &["init", "-q"]), "git init");
  assert!(run_git(&work, &["add", "src/lib.rs"]), "git add");
  assert!(
    run_git(
      &work,
      &[
        "-c",
        "user.email=test@example.com",
        "-c",
        "user.name=test",
        "commit",
        "-q",
        "-m",
        "p2",
      ]
    ),
    "git commit"
  );
  assert!(
    run_git(&work, &["checkout", "-q", "-b", "p2-branch"]),
    "git branch"
  );

  let viz = VisualizeProcess::spawn(&work);
  let (status, body) = http_get(&viz.url, "/api/meta");
  assert_eq!(status, 200, "{body}");
  let meta: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(meta["git"], true, "git repo must be detected: {body}");
  assert_eq!(meta["branch"], "p2-branch", "{body}");
  let head = meta["head"].as_str().unwrap_or_else(|| panic!("{body}"));
  assert_eq!(head.len(), 7, "short HEAD expected: {body}");
  assert!(
    meta["stale"].is_boolean()
      && (meta["index_age_seconds"].is_u64() || meta["index_age_seconds"].is_null()),
    "freshness fields stay additive: {body}"
  );

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_meta_without_git() {
  let work = isolated_work_dir("visualize-meta-nogit");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, body) = http_get(&viz.url, "/api/meta");
  assert_eq!(status, 200, "{body}");
  let meta: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(meta["git"], false, "missing git must be honest: {body}");
  assert!(meta["branch"].is_null(), "{body}");
  assert!(meta["head"].is_null(), "{body}");

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_p2_pagination_and_root_filter() {
  let work = isolated_work_dir("visualize-p2-params");
  ctxspan_cmd(&work).arg("init").assert().success();
  write_slice_graph(&work);

  let viz = VisualizeProcess::spawn(&work);
  let (status, body) = http_get(&viz.url, "/api/neighbors?id=fn:viz::top&depth=2&limit=1");
  assert_eq!(status, 200, "{body}");
  let page: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert!(
    page["nodes"]
      .as_array()
      .map(|list| list.len() <= 1)
      .unwrap_or(false),
    "limit=1 must cap the page: {body}"
  );
  assert!(
    page["omitted_by_limit"].as_u64().unwrap_or(0) >= 1,
    "the page must report what the walk dropped: {body}"
  );

  let (status, _) = http_get(&viz.url, "/api/neighbors?id=fn:viz::top&limit=0");
  assert_eq!(status, 400, "limit=0 is invalid");

  let (status, body) = http_get(&viz.url, "/api/coverage?limit=1");
  assert_eq!(status, 200, "{body}");
  let coverage: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert!(
    coverage["holes"]
      .as_array()
      .map(|list| list.len() <= 1)
      .unwrap_or(false),
    "coverage limit must apply: {body}"
  );

  let (status, body) = http_get(&viz.url, "/api/blast?id=fn:hub::many&depth=3&limit=1");
  assert_eq!(status, 200, "{body}");
  let blast: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert!(
    blast["nodes"]
      .as_array()
      .map(|list| list.len() <= 1)
      .unwrap_or(false),
    "blast limit must apply: {body}"
  );

  let (status, meta_body) = http_get(&viz.url, "/api/meta");
  assert_eq!(status, 200, "{meta_body}");
  let meta: Value =
    serde_json::from_str(&meta_body).unwrap_or_else(|err| panic!("{err}: {meta_body}"));
  let root = meta["root"]
    .as_str()
    .unwrap_or_else(|| panic!("{meta_body}"));
  let (status, body) = http_get(&viz.url, &format!("/api/find?q=viz&root={root}"));
  assert_eq!(status, 200, "{body}");
  let found: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert!(
    found["matches"]
      .as_array()
      .map(|list| !list.is_empty())
      .unwrap_or(false),
    "root filter must keep the matching repo: {body}"
  );

  drop(viz);
  cleanup_work_dir(&work);
}

#[test]
fn visualize_workspace_meta_reports_repos() {
  let work = isolated_work_dir("visualize-workspace");
  for name in ["api", "worker"] {
    let repo = work.join(name);
    std::fs::create_dir_all(&repo).expect("mkdir repo");
    ctxspan_cmd(&repo).arg("init").assert().success();
    write_slice_graph(&repo);
  }
  let yaml = work.join("ctxspan.workspace.yaml");
  std::fs::write(
    &yaml,
    "version: 1\n\nrepos:\n  - name: api\n    root: api\n  - name: worker\n    root: worker\n",
  )
  .expect("write workspace yaml");

  let viz = VisualizeProcess::spawn_args(
    &work,
    &["--workspace", yaml.to_str().expect("workspace path")],
  );
  let (status, body) = http_get(&viz.url, "/api/meta");
  assert_eq!(status, 200, "{body}");
  let meta: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert!(
    meta["root"].is_null(),
    "workspace has no single root: {body}"
  );
  let workspace = meta
    .get("workspace")
    .unwrap_or_else(|| panic!("workspace object missing: {body}"));
  let repos = workspace["repos"]
    .as_array()
    .unwrap_or_else(|| panic!("workspace.repos missing: {body}"));
  assert_eq!(repos.len(), 2, "{body}");
  let names: Vec<&str> = repos
    .iter()
    .filter_map(|repo| repo["name"].as_str())
    .collect();
  assert!(
    names.contains(&"api") && names.contains(&"worker"),
    "{body}"
  );
  for repo in repos {
    assert!(
      repo["nodes"].as_u64().unwrap_or(0) > 0,
      "repo counts must be present: {body}"
    );
  }
  assert!(
    workspace["status"].is_string(),
    "workspace status must be honest: {body}"
  );
  assert!(
    workspace["links_total"].is_u64(),
    "links_total must be present: {body}"
  );

  // Duplicate ids across repos: without `root` the server is ambiguous; with
  // the candidate root it resolves and every returned node carries that root.
  let repo_root = repos[0]["root"]
    .as_str()
    .unwrap_or_else(|| panic!("repo root missing: {body}"));
  let (status, body) = http_get(&viz.url, "/api/neighbors?id=fn:hub::many");
  assert_eq!(status, 200, "{body}");
  let ambiguous: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(
    ambiguous["status"], "ambiguous",
    "two identical graphs must be ambiguous without root: {body}"
  );
  let path = format!("/api/neighbors?id=fn:hub::many&root={repo_root}");
  let (status, body) = http_get(&viz.url, &path);
  assert_eq!(status, 200, "{body}");
  let scoped: Value = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
  assert_eq!(
    scoped["status"], "ok",
    "root must resolve the match: {body}"
  );
  assert_eq!(scoped["resolved_id"], "fn:hub::many", "{body}");
  assert!(
    scoped["nodes"]
      .as_array()
      .map(|nodes| nodes
        .iter()
        .any(|node| node["root"].as_str() == Some(repo_root)))
      .unwrap_or(false),
    "resolved nodes must carry the selected repo root: {body}"
  );

  let (status, html) = http_get(&viz.url, "/");
  assert_eq!(status, 200);
  assert!(html.contains("id=\"repo-chips\""), "repo chips container");

  drop(viz);
  cleanup_work_dir(&work);
}

struct VisualizeProcess {
  child: Child,
  url: String,
}

impl Drop for VisualizeProcess {
  fn drop(&mut self) {
    let _ = self.child.kill();
    let _ = self.child.wait();
  }
}

impl VisualizeProcess {
  fn spawn(work: &std::path::Path) -> Self {
    Self::spawn_args(work, &[])
  }

  fn spawn_args(work: &std::path::Path, args: &[&str]) -> Self {
    let mut command = spawn_ctxspan(work);
    command.arg("visualize").arg("--no-open");
    if !args.is_empty() {
      command.args(args);
    }
    let mut child = command
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()
      .expect("spawn ctxspan visualize");
    let url = wait_url(&mut child);
    Self { child, url }
  }
}

fn wait_url(child: &mut Child) -> String {
  let stdout = child.stdout.take().expect("visualize stdout");
  let stderr = child.stderr.take().expect("visualize stderr");
  let (tx, rx) = mpsc::channel();
  thread::spawn(move || {
    for line in BufReader::new(stdout).lines() {
      match line {
        Ok(line) => {
          if tx.send(line).is_err() {
            break;
          }
        }
        Err(_) => break,
      }
    }
  });
  let (err_tx, err_rx) = mpsc::channel();
  thread::spawn(move || {
    let mut text = String::new();
    let _ = BufReader::new(stderr).read_to_string(&mut text);
    let _ = err_tx.send(text);
  });

  let deadline = Instant::now() + Duration::from_secs(20);
  loop {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
      let err = err_rx.try_recv().unwrap_or_default();
      panic!("timeout waiting for visualize URL; stderr: {err}");
    }
    if let Some(status) = child.try_wait().expect("poll visualize") {
      let err = err_rx
        .recv_timeout(Duration::from_secs(1))
        .unwrap_or_default();
      panic!("visualize exited {status}; stderr: {err}");
    }
    match rx.recv_timeout(Duration::from_millis(200)) {
      Ok(line) if line.starts_with("http://127.0.0.1:") => return line,
      Ok(_) => {}
      Err(mpsc::RecvTimeoutError::Timeout) => {}
      Err(mpsc::RecvTimeoutError::Disconnected) => {
        let err = err_rx
          .recv_timeout(Duration::from_secs(1))
          .unwrap_or_default();
        panic!("visualize stdout closed; stderr: {err}");
      }
    }
  }
}

fn http_get(base: &str, path: &str) -> (u16, String) {
  let host = base
    .trim()
    .trim_start_matches("http://")
    .trim_end_matches('/');
  let mut stream = TcpStream::connect(host).unwrap_or_else(|err| panic!("connect {host}: {err}"));
  stream
    .set_read_timeout(Some(Duration::from_secs(5)))
    .unwrap();
  stream
    .set_write_timeout(Some(Duration::from_secs(5)))
    .unwrap();
  let request = format!("GET {path} HTTP/1.0\r\nHost: {host}\r\nConnection: close\r\n\r\n");
  stream
    .write_all(request.as_bytes())
    .unwrap_or_else(|err| panic!("write {path}: {err}"));

  let mut buf = Vec::new();
  loop {
    let mut chunk = [0_u8; 8192];
    match stream.read(&mut chunk) {
      Ok(0) => break,
      Ok(n) => buf.extend_from_slice(&chunk[..n]),
      Err(err) if err.kind() == ErrorKind::WouldBlock || err.kind() == ErrorKind::TimedOut => {
        if buf.is_empty() {
          panic!("timeout reading {path}");
        }
        break;
      }
      Err(err) => panic!("read {path}: {err}"),
    }
  }

  let text = String::from_utf8_lossy(&buf);
  let (head, body) = text
    .split_once("\r\n\r\n")
    .unwrap_or_else(|| panic!("no HTTP headers in response for {path}: {text}"));
  let status = head
    .lines()
    .next()
    .and_then(|line| line.split_whitespace().nth(1))
    .and_then(|code| code.parse().ok())
    .unwrap_or_else(|| panic!("bad status line for {path}: {head}"));
  (status, body.to_owned())
}
