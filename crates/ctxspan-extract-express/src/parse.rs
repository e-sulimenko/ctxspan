use std::path::{Path, PathBuf};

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

fn strip_ts_extension(path: &str) -> String {
  for ext in [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs"] {
    if let Some(stripped) = path.strip_suffix(ext) {
      return stripped.to_owned();
    }
  }
  path.to_owned()
}

fn normalize_relative_path(path: &str) -> String {
  let parts: Vec<&str> = path
    .split('/')
    .filter(|p| !p.is_empty() && *p != ".")
    .collect();
  let mut stack: Vec<&str> = Vec::new();
  for part in parts {
    if part == ".." {
      stack.pop();
    } else {
      stack.push(part);
    }
  }
  stack.join("/")
}

/// Resolve a relative import specifier from a source file path (`./` / `../` only).
pub fn resolve_relative_module(current_file: &str, specifier: &str) -> Option<String> {
  if !(specifier.starts_with("./") || specifier.starts_with("../")) {
    return None;
  }

  let current_dir = Path::new(current_file)
    .parent()
    .unwrap_or_else(|| Path::new(""));
  let joined = current_dir.join(specifier);
  let joined_str = joined.to_string_lossy().replace('\\', "/");
  let without_ext = strip_ts_extension(&joined_str);
  Some(normalize_relative_path(&without_ext))
}

fn module_file_candidates(module_path: &str) -> Vec<String> {
  let exts = [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs"];
  let mut candidates = Vec::new();
  for ext in exts {
    candidates.push(format!("{module_path}{ext}"));
  }
  for ext in exts {
    candidates.push(format!("{module_path}/index{ext}"));
  }
  candidates
}

pub fn resolve_module_file(module_path: &str, indexed_files: &[PathBuf]) -> Option<String> {
  let indexed: Vec<String> = indexed_files
    .iter()
    .map(|p| p.to_string_lossy().replace('\\', "/"))
    .collect();

  for candidate in module_file_candidates(module_path) {
    if indexed.iter().any(|f| f == &candidate) {
      return Some(candidate);
    }
  }
  None
}
