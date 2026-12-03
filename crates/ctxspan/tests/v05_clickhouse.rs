#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::Path;

use ctxspan_config::{default_config_path, Config};
use ctxspan_core::{indexer, GraphStore, IndexOptions};
use ctxspan_extract_clickhouse::ClickHouseExtractor;
use ctxspan_extract_ts::TypeScriptExtractor;

use common::{cleanup_work_dir, isolated_work_dir, repo_root};

const EXTRACTORS: &[&dyn ctxspan_core::Extractor] = &[&TypeScriptExtractor, &ClickHouseExtractor];

fn copy_dir(src: &Path, dst: &Path) {
  fs::create_dir_all(dst).unwrap();
  for entry in std::fs::read_dir(src).unwrap() {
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
fn index_v05_clickhouse() {
  let work = isolated_work_dir("v05-clickhouse");
  copy_dir(&repo_root().join("fixtures/v0.5-clickhouse"), &work);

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

  assert!(store
    .get_node("ch_table:analytics.events")
    .unwrap()
    .is_some());
  assert!(store
    .get_node("ch_column:analytics.events.user_id")
    .unwrap()
    .is_some());
  assert!(store
    .get_node("ch_mv:analytics.events_daily_mv")
    .unwrap()
    .is_some());
  assert!(store.get_node("table:analytics.events").unwrap().is_none());
  assert!(store.get_node("table:public.events").unwrap().is_none());

  let contains = store
    .edges_out("ch_table:analytics.events", "CONTAINS")
    .unwrap();
  assert!(contains
    .iter()
    .any(|(edge, _)| edge.dst == "ch_column:analytics.events.user_id"));

  let mv_reads = store
    .edges_out("ch_mv:analytics.events_daily_mv", "READS")
    .unwrap();
  assert!(mv_reads
    .iter()
    .any(|(edge, _)| edge.dst == "ch_table:analytics.events"));

  let writes = store
    .edges_out("fn:src/queries.ts#insertEvent", "WRITES")
    .unwrap();
  assert!(writes
    .iter()
    .any(|(edge, _)| edge.dst == "ch_table:analytics.events"));

  let reads = store
    .edges_out("fn:src/queries.ts#listEvents", "READS")
    .unwrap();
  assert!(reads
    .iter()
    .any(|(edge, _)| edge.dst == "ch_table:analytics.events"));

  let member_reads = store
    .edges_out("fn:src/queries.ts#AnalyticsRepo.listViaMember", "READS")
    .unwrap();
  assert!(member_reads
    .iter()
    .any(|(edge, _)| edge.dst == "ch_table:analytics.events"));

  assert!(store
    .get_node("ch_table:analytics.extra")
    .unwrap()
    .is_some());
  assert!(store
    .get_node("ch_column:analytics.extra.id")
    .unwrap()
    .is_some());
  let extra_contains = store
    .edges_out("ch_table:analytics.extra", "CONTAINS")
    .unwrap();
  assert!(extra_contains
    .iter()
    .any(|(edge, _)| edge.dst == "ch_column:analytics.extra.id"));
  assert!(store.get_node("ch_table:default.users").unwrap().is_none());
  assert!(store.get_node("table:public.users").unwrap().is_none());

  assert!(store.count_edges_by_source_extractor("clickhouse").unwrap() > 0);

  cleanup_work_dir(&work);
}
