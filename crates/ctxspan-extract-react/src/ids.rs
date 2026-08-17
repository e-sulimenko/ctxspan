use std::path::{Path, PathBuf};

pub fn component_id(file_path: &str, name: &str) -> String {
  format!("component:{file_path}#{name}")
}

pub fn hook_id(file_path: &str, name: &str) -> String {
  format!("hook:{file_path}#{name}")
}

pub fn file_id(file_path: &str) -> String {
  format!("file:{file_path}")
}

pub fn strip_ts_extension(path: &str) -> String {
  for ext in [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs"] {
    if let Some(stripped) = path.strip_suffix(ext) {
      return stripped.to_owned();
    }
  }
  path.to_owned()
}

pub fn normalize_relative_path(path: &str) -> String {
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

pub fn resolve_module_file(module_path: &str, indexed_files: &[String]) -> Option<String> {
  let exts = [".tsx", ".jsx", ".ts", ".js", ".mjs", ".cjs"];
  let mut candidates = Vec::new();
  for ext in exts {
    candidates.push(format!("{module_path}{ext}"));
  }
  for ext in exts {
    candidates.push(format!("{module_path}/index{ext}"));
  }
  for candidate in candidates {
    if indexed_files.iter().any(|f| f == &candidate) {
      return Some(candidate);
    }
  }
  None
}

pub fn indexed_file_paths(files: &[PathBuf]) -> Vec<String> {
  files
    .iter()
    .map(|p| p.to_string_lossy().replace('\\', "/"))
    .collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn builds_ids() {
    assert_eq!(
      component_id("src/UserCard.tsx", "UserCard"),
      "component:src/UserCard.tsx#UserCard"
    );
    assert_eq!(
      hook_id("src/useAuth.ts", "useAuth"),
      "hook:src/useAuth.ts#useAuth"
    );
  }

  #[test]
  fn resolves_relative_import() {
    assert_eq!(
      resolve_relative_module("src/RegisterForm.tsx", "./UserCard"),
      Some("src/UserCard".to_owned())
    );
  }
}
