#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::Path;

use ctxspan_config::{default_config_path, Config};
use ctxspan_core::{indexer, GraphStore, IndexOptions};
use ctxspan_extract_kafka::KafkaExtractor;
use ctxspan_extract_sequelize::SequelizeExtractor;
use ctxspan_extract_ts::TypeScriptExtractor;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

const EXTRACTORS: &[&dyn ctxspan_core::Extractor] =
  &[&TypeScriptExtractor, &SequelizeExtractor, &KafkaExtractor];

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
fn index_v04_sequelize_and_kafkajs() {
  let work = isolated_work_dir("v04-extractors");
  copy_dir(&repo_root().join("fixtures/v0.4-slice"), &work);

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
  assert!(store.get_node("table:public.orders").unwrap().is_some());
  assert!(store.get_node("topic:user.created").unwrap().is_some());
  assert!(store
    .get_node("fn:src/user.service.ts#UserService.create")
    .unwrap()
    .is_some());

  let writes = store
    .edges_out("fn:src/user.service.ts#UserService.create", "WRITES")
    .unwrap();
  assert!(writes
    .iter()
    .any(|(edge, _)| edge.dst == "table:public.users"));

  let reads = store
    .edges_out("fn:src/user.service.ts#UserService.create", "READS")
    .unwrap();
  assert!(reads
    .iter()
    .any(|(edge, _)| edge.dst == "table:public.users"));

  let publishes = store
    .edges_out("fn:src/publisher.ts#publishUser", "PUBLISHES")
    .unwrap();
  assert!(publishes
    .iter()
    .any(|(edge, _)| edge.dst == "topic:user.created"));

  let consumes = store
    .edges_out("fn:src/consumer.ts#run", "CONSUMES")
    .unwrap();
  assert!(consumes
    .iter()
    .any(|(edge, _)| edge.dst == "topic:user.created"));

  assert!(store
    .get_node("fn:src/chat.service.ts#ChatService.list")
    .unwrap()
    .is_some());
  assert!(store
    .get_node("table:public.conversations")
    .unwrap()
    .is_some());

  let inject_reads = store
    .edges_out("fn:src/chat.service.ts#ChatService.list", "READS")
    .unwrap();
  assert!(inject_reads
    .iter()
    .any(|(edge, _)| edge.dst == "table:public.conversations"));
  assert!(store.get_node("table:public.SkipModel").unwrap().is_none());
  assert!(store.get_node("table:public.SkipModels").unwrap().is_none());
  assert!(store.get_node("topic:dynamicTopic").unwrap().is_none());

  assert!(store.count_edges_by_source_extractor("sequelize").unwrap() > 0);
  assert!(store.count_edges_by_source_extractor("kafkajs").unwrap() > 0);

  cleanup_work_dir(&work);
}
