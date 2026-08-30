use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

pub mod paths;

pub use paths::{
  default_config_path, graph_db_path, project_dir, CONFIG_FILE, CTXSPAN_DIR, GRAPH_DB_FILE,
};

pub const CONFIG_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexConfig {
  #[serde(default = "default_incremental")]
  pub incremental: bool,
}

fn default_incremental() -> bool {
  true
}

impl Default for IndexConfig {
  fn default() -> Self {
    Self {
      incremental: default_incremental(),
    }
  }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Config {
  pub version: u32,
  #[serde(default = "default_root")]
  pub root: PathBuf,
  #[serde(default)]
  pub ignore: Vec<String>,
  #[serde(default = "default_languages")]
  pub languages: Vec<String>,
  #[serde(default)]
  pub index: IndexConfig,
}

fn default_root() -> PathBuf {
  PathBuf::from("..")
}

fn default_languages() -> Vec<String> {
  vec!["rust".to_owned()]
}

impl Default for Config {
  fn default() -> Self {
    Self::template()
  }
}

impl Config {
  /// Config written by `ctxspan init` for a repo at `repo_root`.
  pub fn template() -> Self {
    Self {
      version: CONFIG_VERSION,
      root: default_root(),
      ignore: vec![
        "target/".to_owned(),
        "**/node_modules/".to_owned(),
        format!("{}/", paths::CTXSPAN_DIR),
      ],
      languages: default_languages(),
      index: IndexConfig::default(),
    }
  }

  pub fn load(path: &Path) -> Result<Self> {
    let content =
      fs::read_to_string(path).with_context(|| format!("read config {}", path.display()))?;
    let config: Self =
      serde_yaml::from_str(&content).with_context(|| format!("parse config {}", path.display()))?;
    if config.version != CONFIG_VERSION {
      bail!(
        "unsupported config version {} (expected {CONFIG_VERSION})",
        config.version
      );
    }
    Ok(config)
  }

  pub fn write(&self, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
      fs::create_dir_all(parent)
        .with_context(|| format!("create directory {}", parent.display()))?;
    }
    let content = serde_yaml::to_string(self).context("serialize config to YAML")?;
    fs::write(path, content).with_context(|| format!("write config {}", path.display()))?;
    Ok(())
  }

  /// Create `.ctxspan/ctxspan.yaml` in `repo_root`. Returns path to the config file.
  pub fn init_at(repo_root: &Path, force: bool) -> Result<PathBuf> {
    let repo_root = fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let config_path = default_config_path(&repo_root);

    if config_path.exists() && !force {
      bail!(
        "{} already exists; use --force to overwrite",
        config_path.display()
      );
    }

    Self::template().write(&config_path)?;
    ensure_gitignore(&repo_root)?;
    Ok(config_path)
  }

  /// Repository root to index: parent of config dir + `root` (default `..` → repo root).
  pub fn repo_root(&self, config_path: &Path) -> Result<PathBuf> {
    let base = config_path
      .parent()
      .context("config path must have a parent directory")?;
    let root = base.join(&self.root);
    fs::canonicalize(&root).or(Ok(root))
  }

  pub fn graph_db_path(&self, config_path: &Path) -> PathBuf {
    let _ = self;
    graph_db_path(config_path)
  }
}

const GITIGNORE_CTXSPAN: &str = ".ctxspan/";

fn gitignore_has_ctxspan(content: &str) -> bool {
  content.lines().any(|line| {
    let trimmed = line.trim();
    trimmed == paths::CTXSPAN_DIR || trimmed == GITIGNORE_CTXSPAN
  })
}

/// Append `.ctxspan/` to the repo `.gitignore` if missing. Creates the file when absent.
fn ensure_gitignore(repo_root: &Path) -> Result<()> {
  let path = repo_root.join(".gitignore");
  let existing = if path.exists() {
    fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?
  } else {
    String::new()
  };

  if gitignore_has_ctxspan(&existing) {
    return Ok(());
  }

  let mut out = existing;
  if !out.is_empty() && !out.ends_with('\n') {
    out.push('\n');
  }
  out.push_str(GITIGNORE_CTXSPAN);
  out.push('\n');
  fs::write(&path, out).with_context(|| format!("write {}", path.display()))?;
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::env;

  #[test]
  fn init_creates_ctxspan_dir_and_config() {
    let tmp = env::temp_dir().join(format!("ctxspan-init-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let config_path = Config::init_at(&tmp, false).unwrap();
    let expected = default_config_path(&tmp);
    assert_eq!(
      fs::canonicalize(&config_path).unwrap(),
      fs::canonicalize(&expected).unwrap()
    );
    assert!(config_path.is_file());

    let loaded = Config::load(&config_path).unwrap();
    assert_eq!(loaded.version, 1);
    assert_eq!(loaded.index.incremental, true);
    assert_eq!(loaded.root, PathBuf::from(".."));
    assert!(loaded.ignore.iter().any(|i| i.contains(".ctxspan")));

    let repo = loaded.repo_root(&config_path).unwrap();
    assert_eq!(repo, fs::canonicalize(&tmp).unwrap());

    let graph_path = loaded.graph_db_path(&config_path);
    assert_eq!(graph_path.file_name().unwrap(), "graph.db");
    assert_eq!(
      fs::canonicalize(graph_path.parent().unwrap()).unwrap(),
      fs::canonicalize(config_path.parent().unwrap()).unwrap()
    );

    let gitignore = fs::read_to_string(tmp.join(".gitignore")).unwrap();
    assert_eq!(gitignore, ".ctxspan/\n");

    assert!(Config::init_at(&tmp, false).is_err());
    let gitignore_after_refused = fs::read_to_string(tmp.join(".gitignore")).unwrap();
    assert_eq!(gitignore_after_refused, ".ctxspan/\n");

    let _ = fs::remove_dir_all(&tmp);
  }

  fn unique_tmp(name: &str) -> PathBuf {
    let tmp = env::temp_dir().join(format!(
      "ctxspan-{name}-{}-{}",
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
  fn init_appends_ctxspan_to_existing_gitignore() {
    let tmp = unique_tmp("init-gitignore-append");
    fs::write(tmp.join(".gitignore"), "target/\n*.log").unwrap();

    Config::init_at(&tmp, false).unwrap();

    let gitignore = fs::read_to_string(tmp.join(".gitignore")).unwrap();
    assert_eq!(gitignore, "target/\n*.log\n.ctxspan/\n");

    let _ = fs::remove_dir_all(&tmp);
  }

  #[test]
  fn init_skips_gitignore_if_ctxspan_already_present() {
    let tmp = unique_tmp("init-gitignore-present");
    fs::write(tmp.join(".gitignore"), "target/\n.ctxspan/\nCargo.lock\n").unwrap();

    Config::init_at(&tmp, false).unwrap();

    let gitignore = fs::read_to_string(tmp.join(".gitignore")).unwrap();
    assert_eq!(gitignore, "target/\n.ctxspan/\nCargo.lock\n");

    let _ = fs::remove_dir_all(&tmp);
  }

  #[test]
  fn init_skips_gitignore_if_ctxspan_without_slash() {
    let tmp = unique_tmp("init-gitignore-no-slash");
    fs::write(tmp.join(".gitignore"), ".ctxspan\n").unwrap();

    Config::init_at(&tmp, false).unwrap();

    let gitignore = fs::read_to_string(tmp.join(".gitignore")).unwrap();
    assert_eq!(gitignore, ".ctxspan\n");

    let _ = fs::remove_dir_all(&tmp);
  }

  #[test]
  fn roundtrip_yaml() {
    let tmp = env::temp_dir().join(format!("ctxspan-yaml-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let path = tmp.join("ctxspan.yaml");
    let config = Config::template();
    config.write(&path).unwrap();
    let loaded = Config::load(&path).unwrap();
    assert_eq!(config, loaded);

    let _ = fs::remove_dir_all(&tmp);
  }
}
