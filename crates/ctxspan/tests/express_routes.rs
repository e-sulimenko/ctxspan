use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ctxspan_config::{default_config_path, Config};
use ctxspan_core::{indexer, GraphStore, IndexOptions};
use ctxspan_extract_express::ExpressRoutesExtractor;
use ctxspan_extract_ts::TypeScriptExtractor;

fn temp_repo() -> PathBuf {
  let path = std::env::temp_dir().join(format!(
    "ctxspan-express-index-{}-{}",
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

const EXTRACTORS: &[&dyn ctxspan_core::Extractor] =
  &[&TypeScriptExtractor, &ExpressRoutesExtractor];

#[test]
fn index_express_route_handles_fn() {
  let root = temp_repo();
  write(
    &root.join("src/routes.ts"),
    r#"
export function getUsers() {}
export function createUser() {}
export function getUser() {}

export function mount(app, router) {
  app.get('/users', getUsers);
  app.post('/users', createUser);
  router.get('/users/:id', auth, getUser);
}
"#,
  );

  Config::init_at(&root, true).unwrap();
  let config_path = default_config_path(&root);
  let config = Config::load(&config_path).unwrap();
  let repo_root = config.repo_root(&config_path).unwrap();
  let graph_path = config.graph_db_path(&config_path);

  let plan = indexer::plan(&repo_root, &config.ignore).unwrap();
  indexer::run(&plan, EXTRACTORS, &graph_path, IndexOptions::default()).unwrap();

  let store = GraphStore::open(&graph_path).unwrap();
  assert!(store.get_node("route:GET /users").unwrap().is_some());
  assert!(store.get_node("route:POST /users").unwrap().is_some());
  assert!(store.get_node("route:GET /users/:id").unwrap().is_some());

  let handles_get = store.edges_out("route:GET /users", "HANDLES").unwrap();
  assert!(handles_get
    .iter()
    .any(|(edge, _)| { edge.dst == "fn:src/routes.ts#getUsers" && edge.confidence >= 0.85 }));

  let handles_post = store.edges_out("route:POST /users", "HANDLES").unwrap();
  assert!(handles_post
    .iter()
    .any(|(edge, _)| edge.dst == "fn:src/routes.ts#createUser"));

  let handles_param = store.edges_out("route:GET /users/:id", "HANDLES").unwrap();
  assert!(handles_param
    .iter()
    .any(|(edge, _)| edge.dst == "fn:src/routes.ts#getUser"));

  assert!(
    store
      .count_edges_by_source_extractor("express-routes")
      .unwrap()
      > 0
  );

  let _ = fs::remove_dir_all(&root);
}

#[test]
fn index_express_via_cli() {
  let root = temp_repo();
  write(
    &root.join("src/app.ts"),
    r#"
export function listUsers() {}
export function mount(app) {
  app.get('/api/users', listUsers);
}
"#,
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
  assert!(store.get_node("route:GET /api/users").unwrap().is_some());
  let handles = store.edges_out("route:GET /api/users", "HANDLES").unwrap();
  assert!(handles
    .iter()
    .any(|(edge, _)| edge.dst == "fn:src/app.ts#listUsers"));
  assert!(
    store
      .count_edges_by_source_extractor("express-routes")
      .unwrap()
      > 0
  );

  let _ = fs::remove_dir_all(&root);
}

#[test]
fn index_express_mount_prefix() {
  let root = temp_repo();
  write(
    &root.join("src/roles.ts"),
    r#"
import { Router } from 'express'

export function getRoles() {}

const router = Router()
router.get('/roles', getRoles)
export default router
"#,
  );
  write(
    &root.join("src/app.ts"),
    r#"
import roles from './roles'

export function mount(app) {
  app.use('/user', roles)
}
"#,
  );

  Config::init_at(&root, true).unwrap();
  let config_path = default_config_path(&root);
  let config = Config::load(&config_path).unwrap();
  let repo_root = config.repo_root(&config_path).unwrap();
  let graph_path = config.graph_db_path(&config_path);

  let plan = indexer::plan(&repo_root, &config.ignore).unwrap();
  indexer::run(&plan, EXTRACTORS, &graph_path, IndexOptions::default()).unwrap();

  let store = GraphStore::open(&graph_path).unwrap();
  assert!(store.get_node("route:GET /user/roles").unwrap().is_some());
  assert!(store.get_node("route:GET /roles").unwrap().is_none());
  let handles = store.edges_out("route:GET /user/roles", "HANDLES").unwrap();
  assert!(handles
    .iter()
    .any(|(edge, _)| edge.dst == "fn:src/roles.ts#getRoles"));

  let _ = fs::remove_dir_all(&root);
}
