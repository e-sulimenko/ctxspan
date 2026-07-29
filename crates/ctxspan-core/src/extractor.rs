use std::path::PathBuf;

use anyhow::Result;

use crate::graph::{Edge, Node};

#[derive(Debug, Clone)]
pub struct ExtractContext {
  pub repo_root: PathBuf,
  pub files: Vec<PathBuf>,
}

impl ExtractContext {
  pub fn new(repo_root: impl Into<PathBuf>, files: Vec<PathBuf>) -> Self {
    Self {
      repo_root: repo_root.into(),
      files,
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
