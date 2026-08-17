use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ctxspan_config::{default_config_path, Config};
use ctxspan_core::{indexer, GraphStore, IndexOptions};
use ctxspan_extract_rust::RustExtractor;
use ctxspan_extract_sql::SqlMigrationsExtractor;
use ctxspan_extract_ts::TypeScriptExtractor;

fn temp_repo() -> PathBuf {
  let path = std::env::temp_dir().join(format!(
    "ctxspan-ts-index-{}-{}",
    std::process::id(),
    SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap()
      .as_nanos()
  ));
  let _ = fs::remove_dir_all(&path);
  fs::create_dir_all(&path).unwrap();
  path
}

fn write(path: &Path, content: &str) {
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent).unwrap();
  }
  fs::write(path, content).unwrap();
}

#[test]
fn index_includes_typescript_nodes() {
  let root = temp_repo();
  write(
    &root.join("src/api/users.ts"),
    "import { helper } from './util';\nexport function createUser() { helper(); }",
  );
  write(&root.join("src/api/util.ts"), "export function helper() {}");
  write(
    &root.join("src/models/User.ts"),
    "export class User { save() {} }",
  );

  Config::init_at(&root, true).unwrap();
  let config_path = default_config_path(&root);
  let config = Config::load(&config_path).unwrap();
  let repo_root = config.repo_root(&config_path).unwrap();
  let graph_path = config.graph_db_path(&config_path);

  let plan = indexer::plan(&repo_root, &config.ignore).unwrap();
  assert!(plan.files.iter().any(|p| p == "src/api/users.ts"));

  indexer::run(
    &plan,
    &[
      &RustExtractor,
      &SqlMigrationsExtractor,
      &TypeScriptExtractor,
    ],
    &graph_path,
    IndexOptions::default(),
  )
  .unwrap();

  let store = GraphStore::open(&graph_path).unwrap();
  assert!(store.get_node("mod:src/api/users").unwrap().is_some());
  assert!(store
    .get_node("fn:src/api/users.ts#createUser")
    .unwrap()
    .is_some());
  assert!(store
    .get_node("class:src/models/User.ts#User")
    .unwrap()
    .is_some());
  assert!(
    store
      .count_edges_by_source_extractor("typescript-core")
      .unwrap()
      > 0
  );

  let imports = store.edges_out("mod:src/api/users", "IMPORTS").unwrap();
  assert!(!imports.is_empty());

  let calls = store
    .edges_out("fn:src/api/users.ts#createUser", "CALLS")
    .unwrap()
    .iter()
    .any(|(edge, _)| edge.dst == "fn:src/api/util.ts#helper");
  assert!(calls);

  let _ = fs::remove_dir_all(&root);
}

#[test]
fn index_typescript_via_cli() {
  let root = temp_repo();
  write(&root.join("src/handler.ts"), "export function handle() {}");

  assert_cmd::cargo::cargo_bin_cmd!("ctxspan")
    .current_dir(&root)
    .args(["init", "--force"])
    .assert()
    .success();

  assert_cmd::cargo::cargo_bin_cmd!("ctxspan")
    .current_dir(&root)
    .args(["index"])
    .assert()
    .success();

  let config_path = default_config_path(&root);
  let config = Config::load(&config_path).unwrap();
  let graph_path = config.graph_db_path(&config_path);
  let store = GraphStore::open(&graph_path).unwrap();
  assert!(store
    .get_node("fn:src/handler.ts#handle")
    .unwrap()
    .is_some());

  let _ = fs::remove_dir_all(&root);
}
