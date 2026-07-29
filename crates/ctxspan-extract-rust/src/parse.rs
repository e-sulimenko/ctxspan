use anyhow::{Context, Result};
use tree_sitter::{Language, Parser, Tree};

pub fn rust_language() -> Language {
  tree_sitter_rust::LANGUAGE.into()
}

pub fn parse_source(source: &str) -> Result<Tree> {
  let mut parser = Parser::new();
  parser
    .set_language(&rust_language())
    .context("set Rust tree-sitter language")?;
  parser
    .parse(source, None)
    .context("parse Rust source")
}
