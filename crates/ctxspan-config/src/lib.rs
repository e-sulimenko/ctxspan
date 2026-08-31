use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

pub mod paths;

pub use paths::{
  default_config_path, find_repo_config_yaml, find_repo_graph_db, find_repo_root_with_ctxspan,
  graph_db_path, home_config_path, home_ctxspan_dir, project_dir, repo_graph_db, walk_up,
  CONFIG_FILE, CTXSPAN_DIR, GRAPH_DB_FILE, HOME_ENV,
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
  /// Relative to the yaml file's parent (fixture `--config` layout). Unused for home yaml.
  #[serde(default = "default_root")]
  pub root: PathBuf,
  #[serde(default)]
  pub ignore: Vec<String>,
  #[serde(default)]
  pub index: IndexConfig,
}

fn default_root() -> PathBuf {
  PathBuf::from("..")
}

fn default_ignore() -> Vec<String> {
  vec![
    "target/".to_owned(),
    "**/node_modules/".to_owned(),
    format!("{}/", paths::CTXSPAN_DIR),
  ]
}

impl Default for Config {
  fn default() -> Self {
    Self::template()
  }
}

impl Config {
  /// Home / default settings: ignore + incremental. No `languages`, no meaningful `root`.
  pub fn template() -> Self {
    Self {
      version: CONFIG_VERSION,
      root: default_root(),
      ignore: default_ignore(),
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

  /// Serialize home yaml without `root` / `languages`.
  pub fn write_home(&self, path: &Path) -> Result<()> {
    #[derive(Serialize)]
    struct HomeFile<'a> {
      version: u32,
      ignore: &'a [String],
      index: &'a IndexConfig,
    }
    if let Some(parent) = path.parent() {
      fs::create_dir_all(parent)
        .with_context(|| format!("create directory {}", parent.display()))?;
    }
    let file = HomeFile {
      version: self.version,
      ignore: &self.ignore,
      index: &self.index,
    };
    let content = serde_yaml::to_string(&file).context("serialize config to YAML")?;
    fs::write(path, content).with_context(|| format!("write config {}", path.display()))?;
    Ok(())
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

  /// Ensure `~/.ctxspan/ctxspan.yaml` exists (or `home_dir/ctxspan.yaml`).
  pub fn ensure_home_yaml(home_dir: &Path, force: bool) -> Result<PathBuf> {
    let config_path = home_dir.join(CONFIG_FILE);
    if config_path.exists() && !force {
      return Ok(config_path);
    }
    Self::template().write_home(&config_path)?;
    Ok(config_path)
  }

  /// Create repo `.ctxspan/` (no yaml) + gitignore; ensure home yaml.
  /// Returns the home config path.
  pub fn init_at(repo_root: &Path, force: bool) -> Result<PathBuf> {
    Self::init_at_with_home(repo_root, &home_ctxspan_dir(), force)
  }

  pub fn init_at_with_home(repo_root: &Path, home_dir: &Path, force: bool) -> Result<PathBuf> {
    let repo_root = fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let ctxspan_dir = repo_root.join(CTXSPAN_DIR);
    fs::create_dir_all(&ctxspan_dir)
      .with_context(|| format!("create directory {}", ctxspan_dir.display()))?;

    let home = Self::ensure_home_yaml(home_dir, force)?;
    ensure_gitignore(&repo_root)?;
    Ok(home)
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
  fn init_creates_ctxspan_dir_without_repo_yaml() {
    let tmp = unique_tmp("init-no-repo-yaml");
    let home = unique_tmp("init-home");

    let home_yaml = Config::init_at_with_home(&tmp, &home, false).unwrap();
    assert_eq!(home_yaml, home.join(CONFIG_FILE));
    assert!(home_yaml.is_file());
    assert!(tmp.join(CTXSPAN_DIR).is_dir());
    assert!(!default_config_path(&tmp).exists());

    let loaded = Config::load(&home_yaml).unwrap();
    assert_eq!(loaded.version, 1);
    assert_eq!(loaded.index.incremental, true);
    assert!(loaded.ignore.iter().any(|i| i.contains(".ctxspan")));
    let yaml = fs::read_to_string(&home_yaml).unwrap();
    assert!(!yaml.contains("languages"));
    assert!(!yaml.contains("root:"));

    let gitignore = fs::read_to_string(tmp.join(".gitignore")).unwrap();
    assert_eq!(gitignore, ".ctxspan/\n");

    Config::init_at_with_home(&tmp, &home, false).unwrap();
    let yaml_again = fs::read_to_string(&home_yaml).unwrap();
    assert_eq!(yaml, yaml_again);

    let _ = fs::remove_dir_all(&tmp);
    let _ = fs::remove_dir_all(&home);
  }

  #[test]
  fn init_appends_ctxspan_to_existing_gitignore() {
    let tmp = unique_tmp("init-gitignore-append");
    let home = unique_tmp("init-home-gi");
    fs::write(tmp.join(".gitignore"), "target/\n*.log").unwrap();

    Config::init_at_with_home(&tmp, &home, false).unwrap();

    let gitignore = fs::read_to_string(tmp.join(".gitignore")).unwrap();
    assert_eq!(gitignore, "target/\n*.log\n.ctxspan/\n");

    let _ = fs::remove_dir_all(&tmp);
    let _ = fs::remove_dir_all(&home);
  }

  #[test]
  fn init_skips_gitignore_if_ctxspan_already_present() {
    let tmp = unique_tmp("init-gitignore-present");
    let home = unique_tmp("init-home-gi2");
    fs::write(tmp.join(".gitignore"), "target/\n.ctxspan/\nCargo.lock\n").unwrap();

    Config::init_at_with_home(&tmp, &home, false).unwrap();

    let gitignore = fs::read_to_string(tmp.join(".gitignore")).unwrap();
    assert_eq!(gitignore, "target/\n.ctxspan/\nCargo.lock\n");

    let _ = fs::remove_dir_all(&tmp);
    let _ = fs::remove_dir_all(&home);
  }

  #[test]
  fn init_skips_gitignore_if_ctxspan_without_slash() {
    let tmp = unique_tmp("init-gitignore-no-slash");
    let home = unique_tmp("init-home-gi3");
    fs::write(tmp.join(".gitignore"), ".ctxspan\n").unwrap();

    Config::init_at_with_home(&tmp, &home, false).unwrap();

    let gitignore = fs::read_to_string(tmp.join(".gitignore")).unwrap();
    assert_eq!(gitignore, ".ctxspan\n");

    let _ = fs::remove_dir_all(&tmp);
    let _ = fs::remove_dir_all(&home);
  }

  #[test]
  fn roundtrip_yaml() {
    let tmp = unique_tmp("yaml-roundtrip");
    let path = tmp.join("ctxspan.yaml");
    let config = Config::template();
    config.write(&path).unwrap();
    let loaded = Config::load(&path).unwrap();
    assert_eq!(config, loaded);

    let _ = fs::remove_dir_all(&tmp);
  }

  #[test]
  fn load_ignores_legacy_languages_key() {
    let tmp = unique_tmp("legacy-lang");
    let path = tmp.join("ctxspan.yaml");
    fs::write(
      &path,
      "version: 1\nroot: ..\nlanguages:\n- rust\nignore: []\n",
    )
    .unwrap();
    let loaded = Config::load(&path).unwrap();
    assert_eq!(loaded.version, 1);
    let _ = fs::remove_dir_all(&tmp);
  }
}
