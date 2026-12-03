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
    "ctxspan-pg-index-{}-{}",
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
fn index_pg_query_writes_column() {
  let root = temp_repo();
  write(
    &root.join("migrations/001_users.sql"),
    "CREATE TABLE public.users (user_id UUID);",
  );
  write(
    &root.join("src/db/users.ts"),
    "export async function createUser(pool) { await pool.query('INSERT INTO users (user_id) VALUES ($1)'); }",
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
  let writes = store
    .edges_out("fn:src/db/users.ts#createUser", "WRITES")
    .unwrap();
  assert!(writes
    .iter()
    .any(|(edge, _)| { edge.dst == "column:public.users.user_id" }));
  assert!(store.count_edges_by_source_extractor("pg-queries").unwrap() > 0);

  let _ = fs::remove_dir_all(&root);
}

#[test]
fn index_rust_query_writes_column() {
  let root = temp_repo();
  write(
    &root.join("Cargo.toml"),
    "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
  );
  write(
    &root.join("migrations/001_users.sql"),
    "CREATE TABLE public.users (user_id UUID);",
  );
  write(
    &root.join("src/main.rs"),
    r#"fn create_user() { query("INSERT INTO users (user_id) VALUES ($1)"); }
fn query(_: &str) {}
fn main() {}"#,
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
  let writes = store.edges_out("fn:demo::create_user", "WRITES").unwrap();
  assert!(writes
    .iter()
    .any(|(edge, _)| { edge.dst == "column:public.users.user_id" }));

  let _ = fs::remove_dir_all(&root);
}

#[test]
fn index_rust_prepare_typed_impl_reads_column() {
  let root = temp_repo();
  write(
    &root.join("Cargo.toml"),
    "[package]\nname = \"catalog\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
  );
  write(
    &root.join("migrations/001_peers.sql"),
    "CREATE TABLE public.peers (id INTEGER, name TEXT);",
  );
  write(
    &root.join("src/lib.rs"),
    r#"
pub struct Catalog { pg: i32 }
impl Catalog {
    pub async fn get_peer_id_i32(&self) {
        self.pg.prepare_typed("SELECT id FROM public.peers WHERE name = $1", &[]);
    }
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
  let reads = store
    .edges_out("fn:catalog::Catalog.get_peer_id_i32", "READS")
    .unwrap();
  assert!(reads
    .iter()
    .any(|(edge, _)| edge.dst == "column:public.peers.id"));

  let _ = fs::remove_dir_all(&root);
}
