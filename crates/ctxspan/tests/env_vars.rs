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
    "ctxspan-env-index-{}-{}",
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
fn index_env_reads_and_documents() {
  let root = temp_repo();
  write(&root.join(".env.example"), "JWT_SECRET=changeme\n");
  write(
    &root.join("src/config/auth.ts"),
    "export function verifyToken() { return process.env.JWT_SECRET; }",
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
  assert!(store.get_node("env:JWT_SECRET").unwrap().is_some());
  assert!(store.get_node("file:.env.example").unwrap().is_some());

  let reads = store
    .edges_out("fn:src/config/auth.ts#verifyToken", "READS")
    .unwrap();
  assert!(reads.iter().any(|(edge, _)| edge.dst == "env:JWT_SECRET"));

  let documents = store.edges_out("file:.env.example", "DOCUMENTS").unwrap();
  assert!(documents
    .iter()
    .any(|(edge, _)| edge.dst == "env:JWT_SECRET"));
  assert!(store.count_edges_by_source_extractor("env-vars").unwrap() > 0);

  let _ = fs::remove_dir_all(&root);
}

#[test]
fn index_env_module_and_class_method() {
  let root = temp_repo();
  write(
    &root.join("src/logger.ts"),
    "const level = process.env.LOG_LEVEL || 'debug'\nexport { level }\n",
  );
  write(
    &root.join("src/schema.ts"),
    r#"
class Schema {
  public static async handle() {
    return process.env.NODE_ENV === 'production'
  }
}
export default Schema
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
  let log_reads = store.edges_in("env:LOG_LEVEL", "READS").unwrap();
  assert!(log_reads
    .iter()
    .any(|(_, node)| node.id == "mod:src/logger"));
  let node_reads = store.edges_in("env:NODE_ENV", "READS").unwrap();
  assert!(node_reads
    .iter()
    .any(|(_, node)| node.id == "fn:src/schema.ts#Schema.handle"));

  let _ = fs::remove_dir_all(&root);
}
