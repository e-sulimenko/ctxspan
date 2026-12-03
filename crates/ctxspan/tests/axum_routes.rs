use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ctxspan_config::{default_config_path, Config};
use ctxspan_core::{indexer, GraphStore, IndexOptions};
use ctxspan_extract_env::EnvVarsExtractor;
use ctxspan_extract_mongo::MongoQueriesExtractor;
use ctxspan_extract_rust::{AxumRoutesExtractor, RustExtractor};
use ctxspan_extract_sql::{PgQueriesExtractor, SqlMigrationsExtractor};
use ctxspan_extract_ts::TypeScriptExtractor;

fn temp_repo() -> PathBuf {
  let path = std::env::temp_dir().join(format!(
    "ctxspan-axum-index-{}-{}",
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

const EXTRACTORS: &[&dyn ctxspan_core::Extractor] = &[
  &RustExtractor,
  &AxumRoutesExtractor,
  &SqlMigrationsExtractor,
  &TypeScriptExtractor,
  &PgQueriesExtractor,
  &MongoQueriesExtractor,
  &EnvVarsExtractor,
];

#[test]
fn index_axum_route_handles_fn() {
  let root = temp_repo();
  write(
    &root.join("Cargo.toml"),
    "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
  );
  write(
    &root.join("src/main.rs"),
    r#"
async fn create_user() {}
async fn get_user() {}

fn app() {
  Router::new()
    .route("/api/users", post(create_user))
    .route("/api/users/{id}", get(get_user));
}
"#,
  );

  Config::template()
    .write(&default_config_path(&root))
    .unwrap();
  let config_path = default_config_path(&root);
  let config = Config::load(&config_path).unwrap();
  let repo_root = config.repo_root(&config_path).unwrap();
  let graph_path = config.graph_db_path(&config_path);

  let plan = indexer::plan(&repo_root, &config.ignore).unwrap();
  indexer::run(&plan, EXTRACTORS, &graph_path, IndexOptions::default()).unwrap();

  let store = GraphStore::open(&graph_path).unwrap();
  assert!(store.get_node("route:POST /api/users").unwrap().is_some());
  assert!(store
    .get_node("route:GET /api/users/{id}")
    .unwrap()
    .is_some());

  let handles_post = store.edges_out("route:POST /api/users", "HANDLES").unwrap();
  assert!(handles_post
    .iter()
    .any(|(edge, _)| { edge.dst == "fn:demo::create_user" && edge.confidence >= 0.85 }));

  let handles_get = store
    .edges_out("route:GET /api/users/{id}", "HANDLES")
    .unwrap();
  assert!(handles_get
    .iter()
    .any(|(edge, _)| edge.dst == "fn:demo::get_user"));
  assert!(
    store
      .count_edges_by_source_extractor("axum-routes")
      .unwrap()
      > 0
  );

  let _ = fs::remove_dir_all(&root);
}
