use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::discover;
use crate::extractor::{ExtractContext, ExtractResult, Extractor};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexPlan {
  pub repo_root: PathBuf,
  pub files: Vec<PathBuf>,
}

/// Build an index plan: discover Rust source files under `repo_root`.
pub fn plan(repo_root: &Path, extra_ignore: &[String]) -> Result<IndexPlan> {
  let repo_root = repo_root
    .canonicalize()
    .unwrap_or_else(|_| repo_root.to_path_buf());
  let files = discover::rust_files(&repo_root, extra_ignore)?;
  Ok(IndexPlan { repo_root, files })
}

/// Run extractors over an index plan and merge nodes/edges.
pub fn extract(plan: &IndexPlan, extractors: &[&dyn Extractor]) -> Result<ExtractResult> {
  let ctx = ExtractContext::new(plan.repo_root.clone(), plan.files.clone());
  let mut merged = ExtractResult::default();
  for extractor in extractors {
    let result = extractor.extract(&ctx)?;
    for node in result.nodes {
      if !merged.nodes.iter().any(|n| n.id == node.id) {
        merged.nodes.push(node);
      }
    }
    for edge in result.edges {
      if !merged.edges.iter().any(|e| {
        e.src == edge.src && e.dst == edge.dst && e.kind == edge.kind
      }) {
        merged.edges.push(edge);
      }
    }
  }
  Ok(merged)
}

/// Extract graph and persist to SQLite (full replace).
pub fn run(
  plan: &IndexPlan,
  extractors: &[&dyn Extractor],
  graph_db_path: &Path,
) -> Result<ExtractResult> {
  let result = extract(plan, extractors)?;
  let extractor_name = extractors
    .first()
    .map(|e| e.name())
    .unwrap_or("unknown");
  let mut store = crate::store::GraphStore::open(graph_db_path)?;
  store.replace_all(&result, extractor_name)?;
  Ok(result)
}
