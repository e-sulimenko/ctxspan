#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::Path;

use ctxspan_config::{default_config_path, Config};
use ctxspan_core::{indexer, GraphStore, IndexOptions};
use ctxspan_extract_ts::TypeScriptExtractor;
use ctxspan_extract_typeorm::TypeOrmExtractor;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

const EXTRACTORS: &[&dyn ctxspan_core::Extractor] = &[&TypeScriptExtractor, &TypeOrmExtractor];

fn copy_dir(src: &Path, dst: &Path) {
  fs::create_dir_all(dst).unwrap();
  for entry in fs::read_dir(src).unwrap() {
    let entry = entry.unwrap();
    let name = entry.file_name();
    if name == ".ctxspan" || name == "node_modules" {
      continue;
    }
    let from = entry.path();
    let to = dst.join(&name);
    if entry.file_type().unwrap().is_dir() {
      copy_dir(&from, &to);
    } else {
      fs::copy(&from, &to).unwrap();
    }
  }
}

#[test]
fn index_v05_typeorm() {
  let work = isolated_work_dir("v05-typeorm");
  copy_dir(&repo_root().join("fixtures/v0.5-typeorm"), &work);

  Config::template()
    .write(&default_config_path(&work))
    .unwrap();
  let config_path = default_config_path(&work);
  let config = Config::load(&config_path).unwrap();
  let repo = config.repo_root(&config_path).unwrap();
  let graph_path = config.graph_db_path(&config_path);

  let plan = indexer::plan(&repo, &config.ignore).unwrap();
  indexer::run(&plan, EXTRACTORS, &graph_path, IndexOptions::default()).unwrap();

  let store = GraphStore::open(&graph_path).unwrap();

  assert!(store.get_node("table:public.users").unwrap().is_some());
  assert!(store
    .get_node("column:public.users.email")
    .unwrap()
    .is_some());
  assert!(store
    .get_node("column:public.users.posts")
    .unwrap()
    .is_none());

  let reads = store
    .edges_out("fn:src/users.ts#listUsers", "READS")
    .unwrap();
  assert!(reads
    .iter()
    .any(|(edge, _)| edge.dst == "table:public.users"));

  let writes = store
    .edges_out("fn:src/users.ts#createUser", "WRITES")
    .unwrap();
  assert!(writes
    .iter()
    .any(|(edge, _)| edge.dst == "table:public.users"));

  let inject_reads = store
    .edges_out("fn:src/user.service.ts#UserService.list", "READS")
    .unwrap();
  assert!(inject_reads
    .iter()
    .any(|(edge, _)| edge.dst == "table:public.users"));

  let inject_writes = store
    .edges_out("fn:src/user.service.ts#UserService.create", "WRITES")
    .unwrap();
  assert!(inject_writes
    .iter()
    .any(|(edge, _)| edge.dst == "table:public.users"));

  assert!(store.count_edges_by_source_extractor("typeorm").unwrap() > 0);

  cleanup_work_dir(&work);
}
