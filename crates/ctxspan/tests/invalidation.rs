use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ctxspan_config::{default_config_path, Config};
use ctxspan_core::{indexer, GraphStore, IndexOptions};
use ctxspan_extract_rust::RustExtractor;
use ctxspan_extract_ts::TypeScriptExtractor;

fn temp_repo() -> PathBuf {
  let path = std::env::temp_dir().join(format!(
    "ctxspan-invalid-{}-{}",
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

fn setup_repo(root: &Path) {
  write(
    &root.join("Cargo.toml"),
    "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
  );
  write(&root.join("src/helper.rs"), "pub fn save_user() {}\n");
  write(
    &root.join("src/lib.rs"),
    "mod helper;\nfn handle() { helper::save_user(); }\n",
  );
}

fn index_repo(root: &Path) -> IndexOptions {
  let config_path = default_config_path(root);
  let config = Config::load(&config_path).unwrap();
  let repo_root = config.repo_root(&config_path).unwrap();
  let graph_path = config.graph_db_path(&config_path);
  let options = IndexOptions::default();
  let plan = indexer::plan(&repo_root, &config.ignore).unwrap();
  indexer::run(&plan, &[&RustExtractor], &graph_path, options).unwrap();
  options
}

#[test]
fn invalidation_reindexes_dependent_when_callee_hash_changes() {
  let root = temp_repo();
  setup_repo(&root);
  Config::init_at(&root, true).unwrap();

  index_repo(&root);

  write(&root.join("src/helper.rs"), "pub fn persist_user() {}\n");

  let config_path = default_config_path(&root);
  let config = Config::load(&config_path).unwrap();
  let repo_root = config.repo_root(&config_path).unwrap();
  let graph_path = config.graph_db_path(&config_path);
  let plan = indexer::plan(&repo_root, &config.ignore).unwrap();
  let report = indexer::run(
    &plan,
    &[&RustExtractor],
    &graph_path,
    IndexOptions::default(),
  )
  .unwrap();

  assert_eq!(report.files_indexed, 2);

  let _ = fs::remove_dir_all(&root);
}

#[test]
fn invalidation_removes_stale_call_to_renamed_callee() {
  let root = temp_repo();
  setup_repo(&root);
  Config::init_at(&root, true).unwrap();

  index_repo(&root);

  write(&root.join("src/helper.rs"), "pub fn persist_user() {}\n");

  let config_path = default_config_path(&root);
  let config = Config::load(&config_path).unwrap();
  let repo_root = config.repo_root(&config_path).unwrap();
  let graph_path = config.graph_db_path(&config_path);
  let plan = indexer::plan(&repo_root, &config.ignore).unwrap();
  indexer::run(
    &plan,
    &[&RustExtractor],
    &graph_path,
    IndexOptions::default(),
  )
  .unwrap();

  let store = GraphStore::open(&graph_path).unwrap();
  let edges = store.edges_out("fn:demo::handle", "CALLS").unwrap();
  assert!(!edges
    .iter()
    .any(|(e, _)| e.dst == "fn:demo::helper::save_user"));

  let _ = fs::remove_dir_all(&root);
}

#[test]
fn invalidation_refreshes_calls_when_callee_keeps_wrapper() {
  let root = temp_repo();
  setup_repo(&root);
  Config::init_at(&root, true).unwrap();

  index_repo(&root);

  write(
    &root.join("src/helper.rs"),
    "pub fn save_user() { persist_user(); }\npub fn persist_user() {}\n",
  );

  let config_path = default_config_path(&root);
  let config = Config::load(&config_path).unwrap();
  let repo_root = config.repo_root(&config_path).unwrap();
  let graph_path = config.graph_db_path(&config_path);
  let plan = indexer::plan(&repo_root, &config.ignore).unwrap();
  indexer::run(
    &plan,
    &[&RustExtractor],
    &graph_path,
    IndexOptions::default(),
  )
  .unwrap();

  let store = GraphStore::open(&graph_path).unwrap();
  let handle_calls = store.edges_out("fn:demo::handle", "CALLS").unwrap();
  assert!(handle_calls
    .iter()
    .any(|(e, _)| e.dst == "fn:demo::helper::save_user"));

  let wrapper_calls = store
    .edges_out("fn:demo::helper::save_user", "CALLS")
    .unwrap();
  assert!(wrapper_calls
    .iter()
    .any(|(e, _)| e.dst == "fn:demo::helper::persist_user"));

  let _ = fs::remove_dir_all(&root);
}

#[test]
fn invalidation_e2e_via_cli() {
  let root = temp_repo();
  setup_repo(&root);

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

  write(&root.join("src/helper.rs"), "pub fn persist_user() {}\n");

  assert_cmd::cargo::cargo_bin_cmd!("ctxspan")
    .current_dir(&root)
    .args(["index"])
    .assert()
    .success()
    .stdout(predicates::str::contains("Indexed 2 files"));

  let config_path = default_config_path(&root);
  let config = Config::load(&config_path).unwrap();
  let graph_path = config.graph_db_path(&config_path);
  let store = GraphStore::open(&graph_path).unwrap();
  let edges = store.edges_out("fn:demo::handle", "CALLS").unwrap();
  assert!(!edges
    .iter()
    .any(|(e, _)| e.dst == "fn:demo::helper::save_user"));

  let _ = fs::remove_dir_all(&root);
}

fn setup_reexport_repo(root: &Path) {
  write(
    &root.join("src/c.ts"),
    "export function leaf() { return 1; }\n",
  );
  write(&root.join("src/b.ts"), "export { leaf } from './c';\n");
  write(&root.join("src/a.ts"), "import { leaf } from './b';\n");
}

#[test]
fn invalidation_reindexes_reexport_chain_two_hops() {
  let root = temp_repo();
  setup_reexport_repo(&root);
  Config::init_at(&root, true).unwrap();

  let config_path = default_config_path(&root);
  let config = Config::load(&config_path).unwrap();
  let repo_root = config.repo_root(&config_path).unwrap();
  let graph_path = config.graph_db_path(&config_path);
  let plan = indexer::plan(&repo_root, &config.ignore).unwrap();
  indexer::run(
    &plan,
    &[&TypeScriptExtractor],
    &graph_path,
    IndexOptions::default(),
  )
  .unwrap();

  write(
    &root.join("src/c.ts"),
    "export function leaf() { return 2; }\n",
  );

  let plan = indexer::plan(&repo_root, &config.ignore).unwrap();
  let report = indexer::run(
    &plan,
    &[&TypeScriptExtractor],
    &graph_path,
    IndexOptions::default(),
  )
  .unwrap();

  assert_eq!(report.files_indexed, 3);

  let _ = fs::remove_dir_all(&root);
}
