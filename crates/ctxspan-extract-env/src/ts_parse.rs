use std::path::Path;

use anyhow::{Context, Result};
use tree_sitter::{Language, Parser, Tree};

pub fn parse_source(source: &str, file_path: &str) -> Result<Tree> {
  let mut parser = Parser::new();
  parser
    .set_language(&language_for_path(file_path))
    .with_context(|| format!("set tree-sitter language for {file_path}"))?;
  parser
    .parse(source, None)
    .context("parse TypeScript/JavaScript source")
}

fn language_for_path(file_path: &str) -> Language {
  let ext = Path::new(file_path)
    .extension()
    .and_then(|e| e.to_str())
    .unwrap_or("");

  match ext {
    "tsx" => tree_sitter_typescript::LANGUAGE_TSX.into(),
    "ts" | "mts" | "cts" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
    _ => tree_sitter_javascript::LANGUAGE.into(),
  }
}

pub fn is_ts_file(path: &Path) -> bool {
  matches!(
    path.extension().and_then(|e| e.to_str()),
    Some("ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs")
  )
}

pub fn is_rust_file(path: &Path) -> bool {
  path.extension().is_some_and(|ext| ext == "rs")
}

pub fn is_env_example_file(path: &Path) -> bool {
  path.file_name().and_then(|n| n.to_str()) == Some(".env.example")
}
