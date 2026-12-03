#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::Path;

use ctxspan_config::{default_config_path, Config};
use ctxspan_core::{indexer, GraphStore, IndexOptions};
use ctxspan_extract_rabbitmq::RabbitMqExtractor;
use ctxspan_extract_ts::TypeScriptExtractor;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

const EXTRACTORS: &[&dyn ctxspan_core::Extractor] = &[&TypeScriptExtractor, &RabbitMqExtractor];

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
fn index_v05_rabbitmq() {
  let work = isolated_work_dir("v05-rabbitmq");
  copy_dir(&repo_root().join("fixtures/v0.5-rabbitmq"), &work);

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

  assert!(store.get_node("exchange:events").unwrap().is_some());
  assert!(store.get_node("queue:email.send").unwrap().is_some());
  assert!(store
    .get_node("binding:events→email.send@email.send")
    .unwrap()
    .is_some());

  let binds = store.edges_out("exchange:events", "BINDS").unwrap();
  assert!(binds.iter().any(|(edge, _)| edge.dst == "queue:email.send"));

  let publishes = store
    .edges_out("fn:src/publisher.ts#publishEmail", "PUBLISHES")
    .unwrap();
  assert!(publishes
    .iter()
    .any(|(edge, _)| edge.dst == "exchange:events"));

  let consumes = store
    .edges_out("fn:src/consumer.ts#listenEmail", "CONSUMES")
    .unwrap();
  assert!(consumes
    .iter()
    .any(|(edge, _)| edge.dst == "queue:email.send"));

  assert!(store.count_edges_by_source_extractor("rabbitmq").unwrap() > 0);

  cleanup_work_dir(&work);
}
