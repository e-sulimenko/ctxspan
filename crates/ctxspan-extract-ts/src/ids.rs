use std::path::{Path, PathBuf};

pub fn file_id(relative_path: &Path) -> String {
  let path = relative_path.to_string_lossy().replace('\\', "/");
  format!("file:{path}")
}

/// Module id: repo-relative path without extension (`mod:src/api/users`).
pub fn mod_id_from_file_path(file_path: &str) -> String {
  let without_ext = strip_ts_extension(file_path);
  format!("mod:{without_ext}")
}

pub fn fn_id(file_path: &str, name: &str) -> String {
  format!("fn:{file_path}#{name}")
}

pub fn class_id(file_path: &str, name: &str) -> String {
  format!("class:{file_path}#{name}")
}

pub fn pkg_id(name: &str) -> String {
  format!("pkg:{name}")
}

/// npm package name from a bare specifier (`pg`, `lodash/fp`, `@nestjs/common`).
/// Path-style `@/` is not a package.
pub fn parse_package_name(specifier: &str) -> Option<&str> {
  if specifier.is_empty() || specifier.starts_with('.') || specifier.starts_with('/') {
    return None;
  }
  if specifier.starts_with("@/") {
    return None;
  }
  if specifier.starts_with('@') {
    let rest = specifier.get(1..)?;
    let mut parts = rest.split('/');
    let scope = parts.next()?;
    let pkg = parts.next()?;
    if scope.is_empty() || pkg.is_empty() {
      return None;
    }
    let end = 1 + scope.len() + 1 + pkg.len();
    return specifier.get(..end);
  }
  let name = specifier.split('/').next()?;
  if name.is_empty() {
    None
  } else {
    Some(name)
  }
}

pub fn strip_ts_extension(path: &str) -> String {
  for ext in [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs"] {
    if let Some(stripped) = path.strip_suffix(ext) {
      return stripped.to_owned();
    }
  }
  path.to_owned()
}

/// Normalize a repo-relative path (resolve `.` and `..`).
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

/// Resolve a relative import specifier from a source file path.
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

/// Candidate file paths for a module path (with extensions).
pub fn module_file_candidates(module_path: &str) -> Vec<String> {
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

/// Pick the file path that exists in the indexed file set.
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

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn builds_ids() {
    assert_eq!(file_id(Path::new("src/a.ts")), "file:src/a.ts");
    assert_eq!(mod_id_from_file_path("src/a.ts"), "mod:src/a");
    assert_eq!(fn_id("src/a.ts", "foo"), "fn:src/a.ts#foo");
    assert_eq!(class_id("src/a.ts", "User"), "class:src/a.ts#User");
    assert_eq!(pkg_id("pg"), "pkg:pg");
  }

  #[test]
  fn parses_package_names() {
    assert_eq!(parse_package_name("pg"), Some("pg"));
    assert_eq!(parse_package_name("lodash/fp"), Some("lodash"));
    assert_eq!(parse_package_name("@nestjs/common"), Some("@nestjs/common"));
    assert_eq!(
      parse_package_name("@nestjs/common/dist"),
      Some("@nestjs/common")
    );
    assert!(parse_package_name("@/util").is_none());
    assert!(parse_package_name("@nestjs").is_none());
    assert!(parse_package_name("./x").is_none());
  }

  #[test]
  fn resolves_relative_import() {
    assert_eq!(
      resolve_relative_module("src/api/users.ts", "./util"),
      Some("src/api/util".to_owned())
    );
    assert_eq!(
      resolve_relative_module("src/api/users.ts", "../models/User"),
      Some("src/models/User".to_owned())
    );
  }

  #[test]
  fn rejects_package_import() {
    assert!(resolve_relative_module("src/a.ts", "pg").is_none());
  }
}
