use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Map crate directory (canonical) → package name from `Cargo.toml`.
pub fn discover_crates(repo_root: &Path) -> Result<HashMap<PathBuf, String>> {
  let mut crates = HashMap::new();
  collect_cargo_tomls(repo_root, &mut crates)?;
  Ok(crates)
}

fn collect_cargo_tomls(dir: &Path, out: &mut HashMap<PathBuf, String>) -> Result<()> {
  let entries = fs::read_dir(dir).with_context(|| format!("read directory {}", dir.display()))?;
  for entry in entries {
    let entry = entry?;
    let path = entry.path();
    if path.is_dir() {
      if should_skip_dir(&path) {
        continue;
      }
      collect_cargo_tomls(&path, out)?;
      continue;
    }
    if path.file_name().and_then(|n| n.to_str()) != Some("Cargo.toml") {
      continue;
    }
    if let Some(name) = parse_package_name(&path)? {
      let crate_dir = path
        .parent()
        .map(|p| p.canonicalize().unwrap_or_else(|_| p.to_path_buf()))
        .unwrap_or_else(|| dir.to_path_buf());
      out.insert(crate_dir, name);
    }
  }
  Ok(())
}

fn should_skip_dir(path: &Path) -> bool {
  let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
  matches!(name, "target" | ".git" | ".ctxspan" | "node_modules")
}

fn parse_package_name(cargo_toml: &Path) -> Result<Option<String>> {
  let content = fs::read_to_string(cargo_toml)
    .with_context(|| format!("read {}", cargo_toml.display()))?;
  for line in content.lines() {
    let line = line.trim();
    if line.starts_with('#') {
      continue;
    }
    if let Some(rest) = line.strip_prefix("name") {
      let rest = rest.trim_start();
      if let Some(rest) = rest.strip_prefix('=') {
        let value = rest.trim().trim_matches('"').trim_matches('\'');
        if !value.is_empty() {
          return Ok(Some(value.to_owned()));
        }
      }
    }
  }
  Ok(None)
}

/// Find the crate directory that owns `file` (nearest ancestor with `Cargo.toml`).
pub fn crate_for_file(file: &Path, crates: &HashMap<PathBuf, String>) -> Option<(PathBuf, String)> {
  let mut current = file.parent()?.to_path_buf();
  loop {
    let canonical = current.canonicalize().unwrap_or_else(|_| current.clone());
    if let Some(name) = crates.get(&canonical) {
      return Some((canonical, name.clone()));
    }
    if !current.pop() {
      break;
    }
  }
  None
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;

  #[test]
  fn parses_package_name() {
    let tmp = std::env::temp_dir().join(format!("ctxspan-cargo-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    fs::write(
      tmp.join("Cargo.toml"),
      "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();

    let name = parse_package_name(&tmp.join("Cargo.toml")).unwrap();
    assert_eq!(name, Some("demo".to_owned()));

    let _ = fs::remove_dir_all(&tmp);
  }
}
