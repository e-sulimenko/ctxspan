use std::path::Path;

use anyhow::{Context, Result};
use tree_sitter::{Parser, Tree};

pub fn parse_rust_source(source: &str) -> Result<Tree> {
  let mut parser = Parser::new();
  parser
    .set_language(&tree_sitter_rust::LANGUAGE.into())
    .context("set Rust tree-sitter language")?;
  parser.parse(source, None).context("parse Rust source")
}

pub fn is_rust_file(path: &Path) -> bool {
  path.extension().and_then(|e| e.to_str()) == Some("rs")
}
