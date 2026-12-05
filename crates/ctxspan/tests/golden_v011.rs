#[path = "common/mod.rs"]
mod common;

use std::path::Path;

use predicates::prelude::*;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

fn index_into(work: &Path, fixture: &Path) {
  ctxspan_cmd(work)
    .args(["init", "--force"])
    .assert()
    .success();
  ctxspan_cmd(work)
    .args(["index", fixture.to_str().unwrap()])
    .assert()
    .success();
}

#[test]
fn golden_http_call_node() {
  let work = isolated_work_dir("golden-http-call");
  let fixture = repo_root().join("fixtures/v0.11-http-call");
  let golden = repo_root().join("fixtures/golden/v0.11-http-call.json");
  index_into(&work, &fixture);

  ctxspan_cmd(&work)
    .args(["check", golden.to_str().unwrap()])
    .assert()
    .success()
    .stdout(predicate::str::contains("OK"));

  cleanup_work_dir(&work);
}

#[test]
fn resolved_call_still_links_to_route_without_http_call_twin() {
  let work = isolated_work_dir("golden-http-call-resolved");
  let fixture = repo_root().join("fixtures/fullstack-slice");
  index_into(&work, &fixture);

  let output = ctxspan_cmd(&work)
    .args(["find", "http_call", "--contains"])
    .output()
    .expect("find http_call");
  let text = String::from_utf8_lossy(&output.stdout);
  assert!(
    text.contains("\"total\":0"),
    "resolved fetch must not create an http_call node: {text}"
  );

  cleanup_work_dir(&work);
}
