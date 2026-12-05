//! Paths and filenames for the `.ctxspan/` project directory (like `.cursor/`).

use std::env;
use std::path::{Path, PathBuf};

/// Project metadata directory in the repo root (holds `graph.db`).
pub const CTXSPAN_DIR: &str = ".ctxspan";

/// Config file name (`ctxspan.yaml`).
pub const CONFIG_FILE: &str = "ctxspan.yaml";

/// SQLite graph database inside [`CTXSPAN_DIR`].
pub const GRAPH_DB_FILE: &str = "graph.db";

/// Env override for the home `.ctxspan` directory (tests). Default: `$HOME/.ctxspan`.
pub const HOME_ENV: &str = "CTXSPAN_HOME";

/// Default config path relative to repo root: `.ctxspan/ctxspan.yaml` (fixtures / `--config`).
pub fn default_config_path(repo_root: &Path) -> PathBuf {
  repo_root.join(CTXSPAN_DIR).join(CONFIG_FILE)
}

/// Graph DB for a repository: `<repo>/.ctxspan/graph.db`.
pub fn repo_graph_db(repo_root: &Path) -> PathBuf {
  repo_root.join(CTXSPAN_DIR).join(GRAPH_DB_FILE)
}

/// Graph DB next to a config file inside `.ctxspan/` (fixture `--config` layout).
pub fn graph_db_path(config_path: &Path) -> PathBuf {
  config_path
    .parent()
    .unwrap_or_else(|| Path::new("."))
    .join(GRAPH_DB_FILE)
}

/// Directory that holds config + graph (`.ctxspan/`).
pub fn project_dir(config_path: &Path) -> PathBuf {
  config_path
    .parent()
    .unwrap_or_else(|| Path::new("."))
    .to_path_buf()
}

/// Home settings directory: `CTXSPAN_HOME` or `$HOME/.ctxspan`.
pub fn home_ctxspan_dir() -> PathBuf {
  if let Ok(p) = env::var(HOME_ENV) {
    let p = PathBuf::from(p);
    if !p.as_os_str().is_empty() {
      return p;
    }
  }
  let home = env::var("HOME")
    .or_else(|_| env::var("USERPROFILE"))
    .unwrap_or_else(|_| ".".to_owned());
  PathBuf::from(home).join(CTXSPAN_DIR)
}

/// `~/.ctxspan/ctxspan.yaml` (or `CTXSPAN_HOME/ctxspan.yaml`).
pub fn home_config_path() -> PathBuf {
  home_ctxspan_dir().join(CONFIG_FILE)
}

/// Walk from `start` toward filesystem root until `pred` matches the candidate directory.
pub fn walk_up(start: &Path, pred: impl Fn(&Path) -> bool) -> Option<PathBuf> {
  let mut current = start.to_path_buf();
  if current.is_file() {
    current = current.parent()?.to_path_buf();
  }
  loop {
    if pred(&current) {
      return Some(current);
    }
    if !current.pop() {
      return None;
    }
  }
}

pub fn same_path(a: &Path, b: &Path) -> bool {
  match (a.canonicalize(), b.canonicalize()) {
    (Ok(aa), Ok(bb)) => aa == bb,
    _ => a == b,
  }
}

/// True when `dir/.ctxspan` is the home settings directory (`~/.ctxspan` / `CTXSPAN_HOME`).
fn is_home_ctxspan_dir(dir: &Path) -> bool {
  same_path(&dir.join(CTXSPAN_DIR), &home_ctxspan_dir())
}

/// Walk-up: directory that contains `.ctxspan/ctxspan.yaml`, skipping the home yaml.
pub fn find_repo_config_yaml(start: &Path) -> Option<PathBuf> {
  let home_yaml = home_config_path();
  let dir = walk_up(start, |d| {
    let yaml = default_config_path(d);
    yaml.is_file() && !same_path(&yaml, &home_yaml)
  })?;
  Some(default_config_path(&dir))
}

/// Walk-up: directory that contains `.ctxspan/` (yaml optional). Skips `~/.ctxspan`.
pub fn find_repo_root_with_ctxspan(start: &Path) -> Option<PathBuf> {
  walk_up(start, |d| {
    d.join(CTXSPAN_DIR).is_dir() && !is_home_ctxspan_dir(d)
  })
}

/// Walk-up: `(repo_root, graph.db)` if `.ctxspan/graph.db` exists. Skips home db.
pub fn find_repo_graph_db(start: &Path) -> Option<(PathBuf, PathBuf)> {
  let root = walk_up(start, |d| {
    repo_graph_db(d).is_file() && !is_home_ctxspan_dir(d)
  })?;
  let db = repo_graph_db(&root);
  Some((root, db))
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;

  fn unique_tmp(name: &str) -> PathBuf {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-paths-{name}-{}-{}",
      std::process::id(),
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    tmp
  }

  #[test]
  fn walk_up_finds_nested_ctxspan() {
    let root = unique_tmp("walk");
    fs::create_dir_all(root.join(".ctxspan")).unwrap();
    fs::write(root.join(".ctxspan").join("graph.db"), b"").unwrap();
    let nested = root.join("src").join("lib");
    fs::create_dir_all(&nested).unwrap();

    let found = find_repo_graph_db(&nested).unwrap();
    assert_eq!(
      fs::canonicalize(&found.0).unwrap(),
      fs::canonicalize(&root).unwrap()
    );
    let _ = fs::remove_dir_all(&root);
  }
}
