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
    "ctxspan-sql-index-{}-{}",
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
fn index_includes_migration_schema_nodes() {
  let root = temp_repo();
  write(
    &root.join("Cargo.toml"),
    "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
  );
  write(&root.join("src/lib.rs"), "pub fn noop() {}\n");
  write(
    &root.join("migrations/001_users.sql"),
    "CREATE TABLE public.users (user_id UUID, email TEXT);",
  );

  Config::init_at(&root, true).unwrap();
  let config_path = default_config_path(&root);
  let config = Config::load(&config_path).unwrap();
  let repo_root = config.repo_root(&config_path).unwrap();
  let graph_path = config.graph_db_path(&config_path);

  let plan = indexer::plan(&repo_root, &config.ignore).unwrap();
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
  assert!(store
    .get_node("column:public.users.user_id")
    .unwrap()
    .is_some());
  assert!(store.get_node("table:public.users").unwrap().is_some());
  assert_eq!(
    store
      .count_edges_by_source_extractor("sql-migrations")
      .unwrap(),
    3
  );
  assert!(store.count_edges_by_source_extractor("rust-core").unwrap() > 0);

  let _ = fs::remove_dir_all(&root);
}

#[test]
fn index_sql_via_cli() {
  let root = temp_repo();
  write(
    &root.join("Cargo.toml"),
    "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
  );
  write(&root.join("src/lib.rs"), "pub fn noop() {}\n");
  write(
    &root.join("migrations/001_users.sql"),
    "CREATE TABLE users (id INT);",
  );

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
  assert!(store.get_node("table:public.users").unwrap().is_some());

  let _ = fs::remove_dir_all(&root);
}
