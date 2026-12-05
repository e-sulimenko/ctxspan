use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

pub mod paths;
pub mod workspace;

pub use paths::{
  default_config_path, find_repo_config_yaml, find_repo_graph_db, find_repo_root_with_ctxspan,
  graph_db_path, home_config_path, home_ctxspan_dir, project_dir, repo_graph_db, same_path,
  walk_up, CONFIG_FILE, CTXSPAN_DIR, GRAPH_DB_FILE, HOME_ENV,
};

pub const CONFIG_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexConfig {
  #[serde(default = "default_incremental")]
  pub incremental: bool,
  /// Worker count: `None`/`0` = auto (`min(cores, 8)`); CLI > `CTXSPAN_JOBS` > yaml.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub jobs: Option<usize>,
}

fn default_incremental() -> bool {
  true
}

impl Default for IndexConfig {
  fn default() -> Self {
    Self {
      incremental: default_incremental(),
      jobs: None,
    }
  }
}

/// A scalar option value. Nested maps and sequences are intentionally unsupported.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OptionValue {
  Bool(bool),
  Int(i64),
  Float(f64),
  Str(String),
}

/// `extractors:` section. This is the only key merged home < repo < CLI.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtractorsConfig {
  /// Exact run set. `None` = every registered extractor.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub enable: Option<Vec<String>>,
  /// Removed after `enable`. Union across layers.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub disable: Vec<String>,
  /// `options: { prisma: { field_level: false } }`; `null` unsets a lower layer.
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  pub options: BTreeMap<String, BTreeMap<String, Option<OptionValue>>>,
}

impl ExtractorsConfig {
  pub fn is_default(&self) -> bool {
    self.enable.is_none() && self.disable.is_empty() && self.options.is_empty()
  }

  /// `overlay` wins: `enable` replaces, `disable` unions, `options` merge per key.
  pub fn merge(&self, overlay: &Self) -> Self {
    let enable = overlay.enable.clone().or_else(|| self.enable.clone());

    let mut disable = self.disable.clone();
    for name in &overlay.disable {
      if !disable.contains(name) {
        disable.push(name.clone());
      }
    }

    let mut options = self.options.clone();
    for (extractor, keys) in &overlay.options {
      let slot = options.entry(extractor.clone()).or_default();
      for (key, value) in keys {
        match value {
          Some(value) => {
            slot.insert(key.clone(), Some(value.clone()));
          }
          // Explicit unset, so a repo yaml can turn off a home option.
          None => {
            slot.remove(key);
          }
        }
      }
    }
    Self {
      enable,
      disable,
      options,
    }
  }
}

/// Effective option values an extractor sees. Built from [`ExtractorsConfig`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExtractOptions {
  map: BTreeMap<String, BTreeMap<String, OptionValue>>,
}

impl ExtractOptions {
  pub fn from_config(config: &ExtractorsConfig) -> Self {
    let mut map = BTreeMap::new();
    for (extractor, keys) in &config.options {
      let mut slot = BTreeMap::new();
      for (key, value) in keys {
        if let Some(value) = value {
          slot.insert(key.clone(), value.clone());
        }
      }
      map.insert(extractor.clone(), slot);
    }
    Self { map }
  }

  pub fn get(&self, extractor: &str, key: &str) -> Option<&OptionValue> {
    self.map.get(extractor)?.get(key)
  }

  pub fn bool(&self, extractor: &str, key: &str, default: bool) -> bool {
    match self.get(extractor, key) {
      Some(OptionValue::Bool(value)) => *value,
      _ => default,
    }
  }

  pub fn int(&self, extractor: &str, key: &str) -> Option<i64> {
    match self.get(extractor, key) {
      Some(OptionValue::Int(value)) => Some(*value),
      _ => None,
    }
  }

  pub fn str(&self, extractor: &str, key: &str) -> Option<&str> {
    match self.get(extractor, key) {
      Some(OptionValue::Str(value)) => Some(value),
      _ => None,
    }
  }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Config {
  pub version: u32,
  /// Relative to the yaml file's parent (fixture `--config` layout). Unused for home yaml.
  #[serde(default = "default_root")]
  pub root: PathBuf,
  #[serde(default)]
  pub ignore: Vec<String>,
  #[serde(default)]
  pub index: IndexConfig,
  #[serde(default, skip_serializing_if = "ExtractorsConfig::is_default")]
  pub extractors: ExtractorsConfig,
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
      extractors: ExtractorsConfig::default(),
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
      #[serde(skip_serializing_if = "ExtractorsConfig::is_default")]
      extractors: &'a ExtractorsConfig,
    }
    if let Some(parent) = path.parent() {
      fs::create_dir_all(parent)
        .with_context(|| format!("create directory {}", parent.display()))?;
    }
    let file = HomeFile {
      version: self.version,
      ignore: &self.ignore,
      index: &self.index,
      extractors: &self.extractors,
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

  #[test]
  fn extractors_config_parses_enable_disable_options() {
    let tmp = unique_tmp("extractors-parse");
    let path = tmp.join("ctxspan.yaml");
    fs::write(
      &path,
      "version: 1\nroot: ..\nignore: []\nextractors:\n  enable: [rust-core, prisma]\n  disable: [redux]\n  options:\n    prisma:\n      field_level: false\n      depth: 2\n      ratio: 0.5\n      label: read\n",
    )
    .unwrap();
    let loaded = Config::load(&path).unwrap();
    assert_eq!(
      loaded.extractors.enable.as_deref(),
      Some(&["rust-core".to_owned(), "prisma".to_owned()][..])
    );
    assert_eq!(loaded.extractors.disable, vec!["redux".to_owned()]);
    let prisma = &loaded.extractors.options["prisma"];
    assert_eq!(prisma["field_level"], Some(OptionValue::Bool(false)));
    assert_eq!(prisma["depth"], Some(OptionValue::Int(2)));
    assert_eq!(prisma["ratio"], Some(OptionValue::Float(0.5)));
    assert_eq!(prisma["label"], Some(OptionValue::Str("read".to_owned())));

    let options = ExtractOptions::from_config(&loaded.extractors);
    assert!(!options.bool("prisma", "field_level", true));
    assert!(options.bool("prisma", "missing", true));
    assert_eq!(options.int("prisma", "depth"), Some(2));
    assert_eq!(options.str("prisma", "label"), Some("read"));

    let _ = fs::remove_dir_all(&tmp);
  }

  #[test]
  fn extractors_config_rejects_unknown_keys() {
    let tmp = unique_tmp("extractors-unknown");
    let path = tmp.join("ctxspan.yaml");
    fs::write(
      &path,
      "version: 1\nroot: ..\nignore: []\nextractors:\n  disble: [redux]\n",
    )
    .unwrap();
    let err = format!("{:#}", Config::load(&path).unwrap_err());
    assert!(
      err.contains("disble") || err.contains("unknown field"),
      "{err}"
    );
    let _ = fs::remove_dir_all(&tmp);
  }

  #[test]
  fn extractors_merge_precedence() {
    let home = ExtractorsConfig {
      enable: Some(vec!["rust-core".to_owned(), "typescript-core".to_owned()]),
      disable: vec!["redux".to_owned()],
      options: BTreeMap::from([(
        "prisma".to_owned(),
        BTreeMap::from([
          ("field_level".to_owned(), Some(OptionValue::Bool(false))),
          ("depth".to_owned(), Some(OptionValue::Int(2))),
        ]),
      )]),
    };
    let repo = ExtractorsConfig {
      enable: Some(vec!["typescript-core".to_owned()]),
      disable: vec!["kafkajs".to_owned(), "redux".to_owned()],
      options: BTreeMap::from([(
        "prisma".to_owned(),
        BTreeMap::from([("depth".to_owned(), Some(OptionValue::Int(3)))]),
      )]),
    };
    let merged = home.merge(&repo);
    assert_eq!(
      merged.enable.as_deref(),
      Some(&["typescript-core".to_owned()][..])
    );
    assert_eq!(
      merged.disable,
      vec!["redux".to_owned(), "kafkajs".to_owned()]
    );
    assert_eq!(
      merged.options["prisma"]["field_level"],
      Some(OptionValue::Bool(false))
    );
    assert_eq!(merged.options["prisma"]["depth"], Some(OptionValue::Int(3)));
  }

  #[test]
  fn null_option_unsets_lower_layer() {
    let home = ExtractorsConfig {
      options: BTreeMap::from([(
        "prisma".to_owned(),
        BTreeMap::from([("field_level".to_owned(), Some(OptionValue::Bool(false)))]),
      )]),
      ..ExtractorsConfig::default()
    };
    let repo = ExtractorsConfig {
      options: BTreeMap::from([(
        "prisma".to_owned(),
        BTreeMap::from([("field_level".to_owned(), None)]),
      )]),
      ..ExtractorsConfig::default()
    };
    let merged = home.merge(&repo);
    assert!(merged.options["prisma"].is_empty());
    assert!(ExtractOptions::from_config(&merged)
      .get("prisma", "field_level")
      .is_none());
  }

  #[test]
  fn template_home_yaml_has_no_extractors_section() {
    let tmp = unique_tmp("home-extractors");
    let path = tmp.join(CONFIG_FILE);
    Config::template().write_home(&path).unwrap();
    let yaml = fs::read_to_string(&path).unwrap();
    assert!(!yaml.contains("extractors"), "{yaml}");
    let _ = fs::remove_dir_all(&tmp);
  }

  #[test]
  fn extractors_roundtrip() {
    let tmp = unique_tmp("extractors-roundtrip");
    let path = tmp.join("ctxspan.yaml");
    let mut config = Config::template();
    config.extractors = ExtractorsConfig {
      enable: Some(vec!["rust-core".to_owned()]),
      disable: vec!["redux".to_owned()],
      options: BTreeMap::from([(
        "prisma".to_owned(),
        BTreeMap::from([("field_level".to_owned(), Some(OptionValue::Bool(false)))]),
      )]),
    };
    config.write(&path).unwrap();
    let loaded = Config::load(&path).unwrap();
    assert_eq!(config, loaded);
    let _ = fs::remove_dir_all(&tmp);
  }
}
