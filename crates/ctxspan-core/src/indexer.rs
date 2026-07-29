use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::discover;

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
