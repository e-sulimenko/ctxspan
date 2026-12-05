#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::cargo::cargo_bin_cmd;
use serde_json::Value;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

fn fixture(name: &str) -> PathBuf {
  repo_root().join("fixtures").join(name)
}

fn init_and_index(work: &Path, source: &Path) {
  ctxspan_cmd(work)
    .args(["init", "--force"])
    .assert()
    .success();
  ctxspan_cmd(work)
    .args(["index", source.to_str().unwrap()])
    .assert()
    .success();
}

fn explain_json(work: &Path, name: &str) -> Value {
  let output = ctxspan_cmd(work)
    .args(["explain", name, "--json"])
    .output()
    .expect("run ctxspan explain");
  assert!(
    output.status.success(),
    "explain failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  serde_json::from_slice(&output.stdout).expect("explain json")
}

fn explain_stdout(work: &Path, name: &str) -> String {
  let output = ctxspan_cmd(work)
    .args(["explain", name])
    .output()
    .expect("run ctxspan explain");
  assert!(
    output.status.success(),
    "explain failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  String::from_utf8_lossy(&output.stdout).into_owned()
}

fn assert_snippet_free(value: &Value, allow_long: bool) {
  match value {
    Value::Object(map) => {
      for (key, value) in map {
        assert!(
          !matches!(
            key.as_str(),
            "snippet" | "source" | "code" | "text" | "body"
          ),
          "snippet-like key `{key}` in {value}"
        );
        assert_snippet_free(
          value,
          allow_long || matches!(key.as_str(), "advisory" | "limitations"),
        );
      }
    }
    Value::Array(items) => {
      for item in items {
        assert_snippet_free(item, allow_long);
      }
    }
    Value::String(text) => {
      assert!(
        allow_long || text.chars().count() <= 300,
        "unexpected long string ({} chars): {text}",
        text.chars().count()
      );
    }
    _ => {}
  }
}

fn edge_has_contract_keys(edge: &Value) {
  for key in [
    "id",
    "kind",
    "edge_kind",
    "direction",
    "confidence",
    "provenance",
    "why",
  ] {
    assert!(edge.get(key).is_some(), "edge misses `{key}`: {edge}");
  }
  assert!(edge["provenance"]["extractor"].is_string(), "{edge}");
}

#[test]
fn explain_json_route_lists_handler_with_provenance() {
  let work = isolated_work_dir("explain-route");
  init_and_index(&work, &fixture("fullstack-slice"));

  let json = explain_json(&work, "POST /api/users");
  assert_eq!(json["status"], "ok", "{json}");
  assert_eq!(json["resolved_id"], "route:POST /api/users", "{json}");

  let outgoing = json["outgoing"].as_array().expect("outgoing array");
  let handles = outgoing
    .iter()
    .find(|edge| edge["edge_kind"] == "HANDLES")
    .unwrap_or_else(|| panic!("no HANDLES: {json}"));
  assert_eq!(handles["id"], "fn:src/users.ts#createUser", "{handles}");
  let provenance = &handles["provenance"];
  assert!(
    !provenance["extractor"]
      .as_str()
      .unwrap_or_default()
      .is_empty(),
    "{handles}"
  );
  assert!(provenance["file"].is_string(), "{handles}");
  assert!(provenance["line"].is_u64(), "{handles}");
  for edge in json["incoming"]
    .as_array()
    .unwrap()
    .iter()
    .chain(outgoing.iter())
  {
    edge_has_contract_keys(edge);
  }

  cleanup_work_dir(&work);
}

#[test]
fn explain_json_column_has_writes_and_no_unlinked() {
  let work = isolated_work_dir("explain-column");
  init_and_index(&work, &fixture("fullstack-slice"));

  let json = explain_json(&work, "column:public.users.user_id");
  assert_eq!(json["status"], "ok", "{json}");
  assert!(
    json["incoming"]
      .as_array()
      .unwrap()
      .iter()
      .any(|edge| edge["edge_kind"] == "WRITES"),
    "{json}"
  );
  assert!(json.get("unlinked").is_none(), "{json}");

  let extractors = json["extractors"].as_array().expect("extractors array");
  let pg = extractors
    .iter()
    .find(|note| note["name"] == "pg-queries")
    .unwrap_or_else(|| panic!("no pg-queries note: {json}"));
  assert_eq!(pg["basis"], "edges", "{pg}");
  assert!(!pg["limitations"].as_array().unwrap().is_empty(), "{pg}");
  assert!(pg["doc"]
    .as_str()
    .unwrap_or_default()
    .contains("pg-queries"));

  // The fixture has no READS/WRITES on email: the honest answer is `unlinked`.
  let email = explain_json(&work, "column:public.users.email");
  assert_eq!(email["status"], "unlinked", "{email}");
  assert_eq!(email["partial"], true, "{email}");
  assert!(
    email["unlinked"]
      .as_str()
      .unwrap_or_default()
      .contains("READS"),
    "{email}"
  );

  cleanup_work_dir(&work);
}

#[test]
fn explain_json_is_snippet_free() {
  let work = isolated_work_dir("explain-snippets");
  init_and_index(&work, &fixture("data-slice"));

  for name in ["column:public.users.email", "env:JWT_SECRET"] {
    let json = explain_json(&work, name);
    assert_snippet_free(&json, false);
  }

  cleanup_work_dir(&work);
}

#[test]
fn explain_human_output_has_sections_and_no_safe_wording() {
  let work = isolated_work_dir("explain-human");
  init_and_index(&work, &fixture("fullstack-slice"));

  let stdout = explain_stdout(&work, "POST /api/users");
  let lower = stdout.to_lowercase();
  for expected in ["incoming", "outgoing", "advisory:"] {
    assert!(lower.contains(expected), "missing `{expected}`: {stdout}");
  }
  for banned in ["safe", "безопасно", "полный список", "unused"] {
    assert!(!lower.contains(banned), "banned `{banned}`: {stdout}");
  }

  cleanup_work_dir(&work);
}

#[test]
fn explain_human_no_edges_message() {
  let work = isolated_work_dir("explain-no-edges");
  init_and_index(&work, &fixture("rust-mini"));

  let stdout = explain_stdout(&work, "LegacyConfig");
  assert!(stdout.contains("no static edges"), "{stdout}");
  assert!(stdout.contains("next:"), "{stdout}");
  assert!(stdout.to_lowercase().contains("advisory:"), "{stdout}");

  cleanup_work_dir(&work);
}

#[test]
fn explain_not_found_exits_zero() {
  let work = isolated_work_dir("explain-not-found");
  init_and_index(&work, &fixture("data-slice"));

  let stdout = explain_stdout(&work, "definitely_missing_symbol_xyz");
  assert!(stdout.contains("not found"), "{stdout}");
  assert!(stdout.contains("next:"), "{stdout}");

  cleanup_work_dir(&work);
}

#[test]
fn explain_ambiguous_lists_candidates() {
  let work = isolated_work_dir("explain-ambiguous");
  fs::create_dir_all(work.join("src")).unwrap();
  fs::write(work.join("src/a.ts"), "export function save() {}\n").unwrap();
  fs::write(work.join("src/b.ts"), "export function save() {}\n").unwrap();
  fs::write(work.join("tsconfig.json"), "{\"compilerOptions\":{}}").unwrap();
  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();
  ctxspan_cmd(&work).args(["index", "."]).assert().success();

  let stdout = explain_stdout(&work, "save");
  assert!(stdout.contains("ambiguous"), "{stdout}");
  assert!(stdout.contains("fn:src/a.ts#save"), "{stdout}");
  assert!(stdout.contains("fn:src/b.ts#save"), "{stdout}");
  assert!(stdout.contains("next:"), "{stdout}");

  cleanup_work_dir(&work);
}

#[test]
fn explain_multi_config_adds_root() {
  let work_a = isolated_work_dir("explain-multi-a");
  let work_b = isolated_work_dir("explain-multi-b");
  init_and_index(&work_a, &fixture("rust-mini"));
  init_and_index(&work_b, &fixture("data-slice"));

  let config_a = work_a.join(".ctxspan/ctxspan.yaml");
  let config_b = work_b.join(".ctxspan/ctxspan.yaml");
  ctxspan_config::Config::template().write(&config_a).unwrap();
  ctxspan_config::Config::template().write(&config_b).unwrap();

  let root_a = fs::canonicalize(&work_a).unwrap().display().to_string();
  let config_a_str = config_a.to_str().unwrap();
  let config_b_str = config_b.to_str().unwrap();

  let output = ctxspan_cmd(&work_a)
    .args([
      "--config",
      config_a_str,
      "--config",
      config_b_str,
      "explain",
      "LegacyConfig",
      "--json",
    ])
    .output()
    .expect("run multi-config explain");
  assert!(
    output.status.success(),
    "multi explain failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  let json: Value = serde_json::from_slice(&output.stdout).expect("multi explain json");
  assert_eq!(json["node"]["root"], root_a, "{json}");
  assert!(
    json
      .get("candidates")
      .and_then(Value::as_array)
      .map_or(true, |candidates| candidates.is_empty()),
    "{json}"
  );

  let human = ctxspan_cmd(&work_a)
    .args([
      "--config",
      config_a_str,
      "--config",
      config_b_str,
      "explain",
      "LegacyConfig",
    ])
    .output()
    .expect("run human multi-config explain");
  assert!(
    human.status.success(),
    "human multi explain failed: {}",
    String::from_utf8_lossy(&human.stderr)
  );
  let human = String::from_utf8_lossy(&human.stdout);
  assert!(human.contains("root:"), "{human}");
  assert!(human.contains(&root_a), "{human}");

  // One --config narrows the search to that graph.
  let only_b = ctxspan_cmd(&work_a)
    .args([
      "--config",
      config_b_str,
      "explain",
      "LegacyConfig",
      "--json",
    ])
    .output()
    .expect("run one-config explain");
  assert!(only_b.status.success());
  let only_b: Value = serde_json::from_slice(&only_b.stdout).expect("one-config json");
  assert_eq!(only_b["status"], "not_found", "{only_b}");

  cleanup_work_dir(&work_a);
  cleanup_work_dir(&work_b);
}

#[test]
fn explain_json_is_additive_over_references() {
  let work = isolated_work_dir("explain-additive");
  init_and_index(&work, &fixture("fullstack-slice"));

  let json = explain_json(&work, "POST /api/users");
  for edge in json["incoming"]
    .as_array()
    .unwrap()
    .iter()
    .chain(json["outgoing"].as_array().unwrap().iter())
  {
    edge_has_contract_keys(edge);
    assert!(
      edge["why"].as_str().unwrap_or_default().contains(" "),
      "{edge}"
    );
  }

  let references = ctxspan_cmd(&work)
    .args(["references", "POST /api/users"])
    .output()
    .expect("run references");
  assert!(references.status.success());
  let references: Value = serde_json::from_slice(&references.stdout).expect("references json");
  for edge in references["references"]
    .as_array()
    .expect("references array")
  {
    for key in [
      "id",
      "kind",
      "edge_kind",
      "direction",
      "confidence",
      "provenance",
    ] {
      assert!(edge.get(key).is_some(), "references lost `{key}`: {edge}");
    }
    assert!(edge.get("why").is_none(), "references gained `why`: {edge}");
  }

  cleanup_work_dir(&work);
}

#[test]
fn explain_exit_code_is_one_without_graph_db() {
  let work = isolated_work_dir("explain-no-db");
  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();

  cargo_bin_cmd!("ctxspan")
    .current_dir(&work)
    .env("CTXSPAN_HOME", work.join("_ctxspan_home"))
    .args(["explain", "anything"])
    .assert()
    .failure()
    .code(1);

  cleanup_work_dir(&work);
}
