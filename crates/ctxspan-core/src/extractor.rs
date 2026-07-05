use anyhow::Result;

use crate::graph::{Edge, Node};

#[derive(Debug, Default)]
pub struct ExtractContext;

#[derive(Debug, Default)]
pub struct ExtractResult {
  pub nodes: Vec<Node>,
  pub edges: Vec<Edge>,
}

pub trait Extractor {
  fn name(&self) -> &str;
  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult>;
}
