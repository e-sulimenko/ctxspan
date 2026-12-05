use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use ctxspan_config::ExtractOptions;

use crate::graph::{Edge, Node};
use crate::progress::ProgressState;

#[derive(Debug, Clone)]
pub struct ExtractContext {
  pub repo_root: PathBuf,
  /// Files this run extracts (the changed set on an incremental index).
  pub files: Vec<PathBuf>,
  /// Every file in the plan, even when [`Self::files`] is narrowed by an
  /// incremental run. Module resolution must use this, otherwise an edge to an
  /// unchanged file disappears after its importer is re-extracted.
  pub all_files: Vec<PathBuf>,
  pub seed_nodes: Vec<Node>,
  pub seed_edges: Vec<Edge>,
  /// Per-extractor options from `ctxspan.yaml` (`extractors.options`).
  pub options: ExtractOptions,
  /// Resolved worker count (1 = sequential). Set by the indexer.
  pub jobs: usize,
  /// Optional progress counters, shared with the indexer.
  pub progress: Option<Arc<ProgressState>>,
}

impl ExtractContext {
  pub fn new(repo_root: impl Into<PathBuf>, files: Vec<PathBuf>) -> Self {
    Self {
      repo_root: repo_root.into(),
      all_files: files.clone(),
      files,
      seed_nodes: Vec::new(),
      seed_edges: Vec::new(),
      options: ExtractOptions::default(),
      jobs: 1,
      progress: None,
    }
  }

  pub fn with_seed(
    repo_root: impl Into<PathBuf>,
    files: Vec<PathBuf>,
    seed_nodes: Vec<Node>,
    seed_edges: Vec<Edge>,
  ) -> Self {
    Self {
      repo_root: repo_root.into(),
      all_files: files.clone(),
      files,
      seed_nodes,
      seed_edges,
      options: ExtractOptions::default(),
      jobs: 1,
      progress: None,
    }
  }

  pub fn with_options(mut self, options: ExtractOptions) -> Self {
    self.options = options;
    self
  }

  /// Full plan files for cross-file resolution when [`Self::files`] is narrowed.
  pub fn with_all_files(mut self, all_files: Vec<PathBuf>) -> Self {
    self.all_files = all_files;
    self
  }

  pub fn with_jobs(mut self, jobs: usize) -> Self {
    self.jobs = jobs.max(1);
    self
  }

  pub fn with_progress(mut self, progress: Option<Arc<ProgressState>>) -> Self {
    self.progress = progress;
    self
  }

  /// Same repo, same seeds/options/jobs, a subset of files (one shard).
  pub fn with_files(&self, files: Vec<PathBuf>) -> Self {
    Self {
      repo_root: self.repo_root.clone(),
      files,
      all_files: self.all_files.clone(),
      seed_nodes: self.seed_nodes.clone(),
      seed_edges: self.seed_edges.clone(),
      options: self.options.clone(),
      jobs: self.jobs,
      progress: self.progress.clone(),
    }
  }

  /// Convenience wrapper around [`crate::parallel::map_files_ordered`].
  pub fn map_files<T, F>(&self, files: &[PathBuf], f: F) -> Result<Vec<T>>
  where
    T: Send,
    F: Fn(usize, &Path) -> Result<T> + Sync,
  {
    crate::parallel::map_files_ordered(self.jobs, files, self.progress.as_ref(), f)
  }
}

#[derive(Debug, Default)]
pub struct ExtractResult {
  pub nodes: Vec<Node>,
  pub edges: Vec<Edge>,
}

pub trait Extractor: Send + Sync {
  fn name(&self) -> &str;
  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult>;

  /// Files this extractor actually reads. Used for progress and the parallel
  /// threshold. Cross-file resolution belongs on [`ExtractContext::all_files`],
  /// which is never narrowed by an incremental run.
  fn files_of_interest(&self, files: &[PathBuf]) -> Vec<PathBuf> {
    files.to_vec()
  }

  /// `true` when `extract` is independent per file apart from the seed: the
  /// indexer may split `ctx.files` into contiguous shards, run them in parallel
  /// and concatenate results in plan order.
  ///
  /// Do not enable for extractors that build cross-file maps (symbols, mount
  /// chains, schema -> client) or resolve modules through `ctx.files`.
  fn per_file_independent(&self) -> bool {
    false
  }
}
