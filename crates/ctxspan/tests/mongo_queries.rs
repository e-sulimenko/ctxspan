use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ctxspan_config::{default_config_path, Config};
use ctxspan_core::{indexer, GraphStore, IndexOptions};
use ctxspan_extract_mongo::MongoQueriesExtractor;
use ctxspan_extract_rust::{AxumRoutesExtractor, RustExtractor};
use ctxspan_extract_sql::{PgQueriesExtractor, SqlMigrationsExtractor};
use ctxspan_extract_ts::TypeScriptExtractor;

fn temp_repo() -> PathBuf {
  let path = std::env::temp_dir().join(format!(
    "ctxspan-mongo-index-{}-{}",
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
];

#[test]
fn index_mongo_query_reads_collection() {
  let root = temp_repo();
  write(
    &root.join("src/db/mongo.ts"),
    "export function findUser(db) { return db.collection('users').findOne({}); }",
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
  assert!(store.get_node("collection:users").unwrap().is_some());
  let reads = store
    .edges_out("fn:src/db/mongo.ts#findUser", "READS")
    .unwrap();
  assert!(reads.iter().any(|(edge, _)| edge.dst == "collection:users"));
  assert!(
    store
      .count_edges_by_source_extractor("mongodb-queries")
      .unwrap()
      > 0
  );

  let _ = fs::remove_dir_all(&root);
}
