use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::discover;
use crate::extractor::{ExtractContext, ExtractResult, Extractor};
use crate::hash::hash_file;
use crate::store::GraphStore;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexPlan {
  pub repo_root: PathBuf,
  pub files: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexOptions {
  pub force: bool,
  pub incremental: bool,
}

impl Default for IndexOptions {
  fn default() -> Self {
    Self {
      force: false,
      incremental: true,
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexReport {
  pub files_discovered: usize,
  pub files_indexed: usize,
  pub files_skipped: usize,
  pub nodes: usize,
  pub edges: usize,
}

/// Build an index plan: discover Rust, SQL, TypeScript/JavaScript, env.example, GraphQL, and Prisma files.
pub fn plan(repo_root: &Path, extra_ignore: &[String]) -> Result<IndexPlan> {
  let repo_root = repo_root
    .canonicalize()
    .unwrap_or_else(|_| repo_root.to_path_buf());
  let mut files = discover::rust_files(&repo_root, extra_ignore)?;
  files.extend(discover::sql_files(&repo_root, extra_ignore)?);
  files.extend(discover::typescript_files(&repo_root, extra_ignore)?);
  files.extend(discover::env_example_files(&repo_root, extra_ignore)?);
  files.extend(discover::graphql_files(&repo_root, extra_ignore)?);
  files.extend(discover::prisma_files(&repo_root, extra_ignore)?);
  files.sort();
  files.dedup();
  Ok(IndexPlan { repo_root, files })
}

/// Compute content hashes for all files in the plan.
pub fn plan_hashes(plan: &IndexPlan) -> Result<HashMap<String, String>> {
  let mut hashes = HashMap::new();
  for relative in &plan.files {
    let absolute = plan.repo_root.join(relative);
    let hash = hash_file(&absolute)?;
    hashes.insert(normalize_path(relative), hash);
  }
  Ok(hashes)
}

fn normalize_path(path: &Path) -> String {
  path.to_string_lossy().replace('\\', "/")
}

const INVALIDATION_EDGE_KINDS: &[&str] = &["CALLS", "IMPORTS"];

/// Run extractors over an index plan and merge nodes/edges.
pub fn extract(plan: &IndexPlan, extractors: &[&dyn Extractor]) -> Result<ExtractResult> {
  let ctx = ExtractContext::new(plan.repo_root.clone(), plan.files.clone());
  extract_with_context(&ctx, extractors)
}

fn merge_results(merged: &mut ExtractResult, result: &ExtractResult) {
  for node in &result.nodes {
    if !merged.nodes.iter().any(|n| n.id == node.id) {
      merged.nodes.push(node.clone());
    }
  }
  for edge in &result.edges {
    if !merged
      .edges
      .iter()
      .any(|e| e.src == edge.src && e.dst == edge.dst && e.kind == edge.kind)
    {
      merged.edges.push(edge.clone());
    }
  }
}

fn merge_into_accumulator(acc: &mut ExtractResult, result: &ExtractResult) {
  merge_results(acc, result);
}

fn extract_and_persist(
  store: &mut GraphStore,
  ctx: &ExtractContext,
  extractors: &[&dyn Extractor],
  clear_first: bool,
) -> Result<ExtractResult> {
  if clear_first {
    store.replace_all(&ExtractResult::default(), "")?;
  }

  let mut merged = ExtractResult::default();
  let mut accumulated = ExtractResult {
    nodes: ctx.seed_nodes.clone(),
    edges: ctx.seed_edges.clone(),
  };
  for extractor in extractors {
    let step_ctx = ExtractContext::with_seed(
      ctx.repo_root.clone(),
      ctx.files.clone(),
      accumulated.nodes.clone(),
      accumulated.edges.clone(),
    );
    let result = extractor.extract(&step_ctx)?;
    store.upsert_graph(&result, extractor.name())?;
    merge_results(&mut merged, &result);
    merge_into_accumulator(&mut accumulated, &result);
  }
  Ok(merged)
}

fn extract_with_context(
  ctx: &ExtractContext,
  extractors: &[&dyn Extractor],
) -> Result<ExtractResult> {
  let mut merged = ExtractResult::default();
  let mut accumulated = ExtractResult {
    nodes: ctx.seed_nodes.clone(),
    edges: ctx.seed_edges.clone(),
  };
  for extractor in extractors {
    let step_ctx = ExtractContext::with_seed(
      ctx.repo_root.clone(),
      ctx.files.clone(),
      accumulated.nodes.clone(),
      accumulated.edges.clone(),
    );
    let result = extractor.extract(&step_ctx)?;
    merge_results(&mut merged, &result);
    merge_into_accumulator(&mut accumulated, &result);
  }
  Ok(merged)
}

/// Extract graph and persist to SQLite.
///
/// Incremental mode skips unchanged files by content hash and re-indexes dependents
/// (transitive incoming CALLS/IMPORTS on changed files, including re-export chains).
/// Semantic invalidation (signature without rename) is v0.3.1 #18.
pub fn run(
  plan: &IndexPlan,
  extractors: &[&dyn Extractor],
  graph_db_path: &Path,
  options: IndexOptions,
) -> Result<IndexReport> {
  let file_hashes = plan_hashes(plan)?;
  let discovered_paths: Vec<String> = plan.files.iter().map(|p| normalize_path(p)).collect();
  let files_discovered = discovered_paths.len();

  let mut store = GraphStore::open(graph_db_path)?;
  let stored_hashes = store.all_file_hashes()?;

  let full_rebuild = options.force || !options.incremental || stored_hashes.is_empty();

  if full_rebuild {
    let ctx = ExtractContext::new(plan.repo_root.clone(), plan.files.clone());
    let result = extract_and_persist(&mut store, &ctx, extractors, true)?;

    let hash_entries: Vec<(String, String)> = file_hashes
      .iter()
      .map(|(p, h)| (p.clone(), h.clone()))
      .collect();
    store.replace_file_hashes(&hash_entries)?;

    return Ok(IndexReport {
      files_discovered,
      files_indexed: files_discovered,
      files_skipped: 0,
      nodes: result.nodes.len(),
      edges: result.edges.len(),
    });
  }

  let mut hash_changed_paths = Vec::new();
  let mut unchanged_paths = Vec::new();

  for path in &discovered_paths {
    match stored_hashes.get(path) {
      Some(stored) if stored == file_hashes.get(path).unwrap_or(&String::new()) => {
        unchanged_paths.push(path.clone());
      }
      _ => hash_changed_paths.push(path.clone()),
    }
  }

  let removed_paths: Vec<String> = stored_hashes
    .keys()
    .filter(|p| !discovered_paths.contains(p))
    .cloned()
    .collect();

  let dependent_paths = store.dependent_paths(&hash_changed_paths, INVALIDATION_EDGE_KINDS)?;

  let mut to_index_set: HashSet<String> = hash_changed_paths.iter().cloned().collect();
  for path in dependent_paths {
    to_index_set.insert(path);
  }
  let to_index_paths: Vec<String> = to_index_set.into_iter().collect();

  let files_indexed = to_index_paths.len();
  let files_skipped = discovered_paths
    .len()
    .saturating_sub(files_indexed + removed_paths.len());

  if to_index_paths.is_empty() && removed_paths.is_empty() {
    return Ok(IndexReport {
      files_discovered,
      files_indexed: 0,
      files_skipped,
      nodes: store.node_count()?,
      edges: store.edge_count()?,
    });
  }

  unchanged_paths = discovered_paths
    .iter()
    .filter(|p| !to_index_paths.contains(p) && !removed_paths.contains(p))
    .cloned()
    .collect();

  let seed_nodes = store.nodes_with_paths(&unchanged_paths)?;
  let seed_node_ids: Vec<String> = seed_nodes.iter().map(|n| n.id.clone()).collect();
  let seed_edges = store.edges_touching_nodes(&seed_node_ids)?;

  let to_index_files: Vec<PathBuf> = to_index_paths.iter().map(|p| PathBuf::from(p)).collect();

  let ctx = ExtractContext::with_seed(
    plan.repo_root.clone(),
    to_index_files,
    seed_nodes,
    seed_edges,
  );

  let delete_paths: Vec<String> = to_index_paths
    .iter()
    .chain(removed_paths.iter())
    .cloned()
    .collect();
  store.delete_by_paths(&delete_paths)?;
  extract_and_persist(&mut store, &ctx, extractors, false)?;

  if !hash_changed_paths.is_empty() {
    let hash_entries: Vec<(String, String)> = hash_changed_paths
      .iter()
      .filter_map(|p| file_hashes.get(p).map(|h| (p.clone(), h.clone())))
      .collect();
    store.upsert_file_hashes(&hash_entries)?;
  }
  store.delete_file_hashes(&removed_paths)?;

  Ok(IndexReport {
    files_discovered,
    files_indexed,
    files_skipped,
    nodes: store.node_count()?,
    edges: store.edge_count()?,
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::graph::Node;
  use std::fs;
  use std::time::{SystemTime, UNIX_EPOCH};

  #[derive(Debug, Default)]
  struct MockExtractor;

  impl Extractor for MockExtractor {
    fn name(&self) -> &str {
      "mock"
    }

    fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
      let mut nodes = Vec::new();
      for file in &ctx.files {
        let path = normalize_path(file);
        let id = format!("file:{path}");
        nodes.push(Node {
          id,
          kind: "file".to_owned(),
          name: None,
          path: Some(path),

          line: None,
        });
      }
      Ok(ExtractResult {
        nodes,
        edges: Vec::new(),
      })
    }
  }

  fn temp_dir() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
      "ctxspan-indexer-{}-{}",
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
  fn extractors_accumulate_seed_between_runs() {
    #[derive(Debug, Default)]
    struct FirstExtractor;

    impl Extractor for FirstExtractor {
      fn name(&self) -> &str {
        "first"
      }

      fn extract(&self, _ctx: &ExtractContext) -> Result<ExtractResult> {
        Ok(ExtractResult {
          nodes: vec![Node {
            id: "seed:alpha".into(),
            kind: "test".into(),
            name: Some("alpha".into()),
            path: None,

            line: None,
          }],
          edges: Vec::new(),
        })
      }
    }

    #[derive(Debug, Default)]
    struct SecondExtractor;

    impl Extractor for SecondExtractor {
      fn name(&self) -> &str {
        "second"
      }

      fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
        assert!(ctx.seed_nodes.iter().any(|n| n.id == "seed:alpha"));
        Ok(ExtractResult::default())
      }
    }

    let ctx = ExtractContext::new(PathBuf::from("/tmp"), Vec::new());
    let first: &dyn Extractor = &FirstExtractor;
    let second: &dyn Extractor = &SecondExtractor;
    extract_with_context(&ctx, &[first, second]).unwrap();
  }

  #[test]
  fn incremental_second_run_skips_unchanged() {
    let root = temp_dir();
    write(&root.join("src/a.txt"), "content a");
    write(&root.join("src/b.txt"), "content b");

    // Use rust files discovery won't work - we need a custom plan
    let plan = IndexPlan {
      repo_root: root.clone(),
      files: vec![PathBuf::from("src/a.txt"), PathBuf::from("src/b.txt")],
    };

    let db = root.join("graph.db");
    let extractor: &dyn Extractor = &MockExtractor;
    let options = IndexOptions::default();

    let report1 = run(&plan, &[extractor], &db, options).unwrap();
    assert_eq!(report1.files_indexed, 2);
    assert_eq!(report1.files_skipped, 0);

    let report2 = run(&plan, &[extractor], &db, options).unwrap();
    assert_eq!(report2.files_indexed, 0);
    assert_eq!(report2.files_skipped, 2);

    let _ = fs::remove_dir_all(&root);
  }

  #[test]
  fn force_reindexes_all() {
    let root = temp_dir();
    write(&root.join("src/a.txt"), "content a");

    let plan = IndexPlan {
      repo_root: root.clone(),
      files: vec![PathBuf::from("src/a.txt")],
    };

    let db = root.join("graph.db");
    let extractor: &dyn Extractor = &MockExtractor;

    run(&plan, &[extractor], &db, IndexOptions::default()).unwrap();
    let report = run(
      &plan,
      &[extractor],
      &db,
      IndexOptions {
        force: true,
        incremental: true,
      },
    )
    .unwrap();
    assert_eq!(report.files_indexed, 1);
    assert_eq!(report.files_skipped, 0);

    let _ = fs::remove_dir_all(&root);
  }
}
