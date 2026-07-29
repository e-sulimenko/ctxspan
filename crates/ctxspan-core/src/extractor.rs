use std::path::PathBuf;

use anyhow::Result;

use crate::graph::{Edge, Node};

#[derive(Debug, Clone)]
pub struct ExtractContext {
  pub repo_root: PathBuf,
  pub files: Vec<PathBuf>,
  pub seed_nodes: Vec<Node>,
  pub seed_edges: Vec<Edge>,
}

impl ExtractContext {
  pub fn new(repo_root: impl Into<PathBuf>, files: Vec<PathBuf>) -> Self {
    Self {
      repo_root: repo_root.into(),
      files,
      seed_nodes: Vec::new(),
      seed_edges: Vec::new(),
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
      files,
      seed_nodes,
      seed_edges,
    }
  }
}

#[derive(Debug, Default)]
pub struct ExtractResult {
  pub nodes: Vec<Node>,
  pub edges: Vec<Edge>,
}

pub trait Extractor {
  fn name(&self) -> &str;
  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult>;
}
