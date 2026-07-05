use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Config {
  pub version: u32,
  #[serde(default = "default_root")]
  pub root: PathBuf,
  #[serde(default = "default_output")]
  pub output: PathBuf,
  #[serde(default)]
  pub ignore: Vec<String>,
  #[serde(default = "default_languages")]
  pub languages: Vec<String>,
}

fn default_root() -> PathBuf {
  PathBuf::from(".")
}

fn default_output() -> PathBuf {
  PathBuf::from(".graph")
}

fn default_languages() -> Vec<String> {
  vec!["rust".to_owned()]
}

impl Config {
  /// Load config from YAML file. Full parsing — task 3.
  pub fn load(path: &Path) -> Result<Self> {
    let _ = path;
    bail!("config: not implemented yet. See docs/CONFIG.md and docs/STATUS.md.")
  }
}
