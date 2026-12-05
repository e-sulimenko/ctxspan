//! `ctxspan.workspace.yaml` — several repositories and explicit cross-repo links.
//!
//! This module only parses and validates the file. Building the link artifact
//! (`.ctxspan/workspace.json`) needs every repository's `graph.db`, so it lives
//! in `ctxspan-core`. Unknown YAML fields are kept in `extra` and written back
//! by `workspace remove`; comments are not preserved (machine-managed file).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

pub const WORKSPACE_VERSION: u32 = 1;
pub const WORKSPACE_FILE: &str = "ctxspan.workspace.yaml";
pub const WORKSPACE_FILE_SHORT: &str = "ctxspan.workspace.yml";
pub const DEFAULT_ARTIFACT: &str = ".ctxspan/workspace.json";

/// One cross-repo relation kind. `route` and `rabbit` are explicit-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkKind {
  Topic,
  Queue,
  Exchange,
  Env,
  Http,
  Data,
  Gql,
  Package,
  Rabbit,
  Route,
}

impl LinkKind {
  pub fn as_str(self) -> &'static str {
    match self {
      LinkKind::Topic => "topic",
      LinkKind::Queue => "queue",
      LinkKind::Exchange => "exchange",
      LinkKind::Env => "env",
      LinkKind::Http => "http",
      LinkKind::Data => "data",
      LinkKind::Gql => "gql",
      LinkKind::Package => "package",
      LinkKind::Rabbit => "rabbit",
      LinkKind::Route => "route",
    }
  }

  /// Artifact sort order: infra first, then http, data, package, explicit last.
  pub fn order(self) -> u8 {
    match self {
      LinkKind::Topic => 0,
      LinkKind::Queue => 1,
      LinkKind::Exchange => 2,
      LinkKind::Env => 3,
      LinkKind::Http => 4,
      LinkKind::Data => 5,
      LinkKind::Gql => 6,
      LinkKind::Package => 7,
      LinkKind::Rabbit => 8,
      LinkKind::Route => 9,
    }
  }

  pub fn parse(value: &str) -> Option<Self> {
    Some(match value {
      "topic" => LinkKind::Topic,
      "queue" => LinkKind::Queue,
      "exchange" => LinkKind::Exchange,
      "env" => LinkKind::Env,
      "http" => LinkKind::Http,
      "data" => LinkKind::Data,
      "gql" => LinkKind::Gql,
      "package" => LinkKind::Package,
      "rabbit" => LinkKind::Rabbit,
      "route" => LinkKind::Route,
      _ => return None,
    })
  }

  pub fn is_auto(self) -> bool {
    !matches!(self, LinkKind::Rabbit | LinkKind::Route)
  }
}

impl std::fmt::Display for LinkKind {
  fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(self.as_str())
  }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkDirection {
  #[default]
  Both,
  FromTo,
  ToFrom,
}

impl LinkDirection {
  pub fn as_str(self) -> &'static str {
    match self {
      LinkDirection::Both => "both",
      LinkDirection::FromTo => "from_to",
      LinkDirection::ToFrom => "to_from",
    }
  }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceRepoConfig {
  pub name: String,
  #[serde(default)]
  pub root: PathBuf,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub config: Option<PathBuf>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub package: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExplicitLink {
  pub kind: LinkKind,
  pub from: String,
  pub from_root: String,
  pub to: String,
  pub to_root: String,
  #[serde(default = "default_confidence")]
  pub confidence: f32,
  #[serde(default)]
  pub direction: LinkDirection,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkSuppression {
  pub kind: LinkKind,
  pub id: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub from_root: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub to_root: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LinkPolicy {
  pub http: bool,
  pub env: bool,
  pub topic: bool,
  pub queue: bool,
  pub exchange: bool,
  pub data: bool,
  pub gql: bool,
  pub package: bool,
  pub min_confidence: f32,
  pub data_include_default: bool,
}

impl Default for LinkPolicy {
  fn default() -> Self {
    Self {
      http: true,
      env: true,
      topic: true,
      queue: true,
      exchange: true,
      data: true,
      gql: true,
      package: true,
      min_confidence: 0.5,
      data_include_default: false,
    }
  }
}

/// Names that are too common to prove that two services talk to the same thing.
pub const DEFAULT_IGNORED_ENV: &[&str] = &[
  "PORT",
  "HOST",
  "HOSTNAME",
  "NODE_ENV",
  "LOG_LEVEL",
  "TZ",
  "CI",
  "PATH",
  "HOME",
  "USER",
  "SHELL",
  "TERM",
  "LANG",
  "PWD",
  "DEBUG",
];

pub const DEFAULT_IGNORED_ROUTES: &[&str] = &[
  "/", "/health", "/healthz", "/ready", "/readyz", "/live", "/livez", "/metrics", "/ping",
  "/status", "/version",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LinkIgnore {
  pub env: Vec<String>,
  pub route: Vec<String>,
  pub topic: Vec<String>,
  pub data: Vec<String>,
}

impl Default for LinkIgnore {
  fn default() -> Self {
    Self {
      env: DEFAULT_IGNORED_ENV
        .iter()
        .map(|s| (*s).to_owned())
        .collect(),
      route: DEFAULT_IGNORED_ROUTES
        .iter()
        .map(|s| (*s).to_owned())
        .collect(),
      topic: Vec::new(),
      data: Vec::new(),
    }
  }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceConfig {
  pub version: u32,
  #[serde(default)]
  pub repos: Vec<WorkspaceRepoConfig>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub links: Vec<ExplicitLink>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub suppress: Vec<LinkSuppression>,
  #[serde(default)]
  pub ignore: LinkIgnore,
  #[serde(default)]
  pub link: LinkPolicy,
  #[serde(default = "default_artifact")]
  pub artifact: PathBuf,
  #[serde(flatten)]
  pub extra: serde_yaml::Mapping,
  /// Directory of the yaml file. Set by [`WorkspaceConfig::load`].
  #[serde(skip)]
  pub base_dir: PathBuf,
}

fn default_confidence() -> f32 {
  1.0
}

fn default_artifact() -> PathBuf {
  PathBuf::from(DEFAULT_ARTIFACT)
}

impl Default for WorkspaceConfig {
  fn default() -> Self {
    Self {
      version: WORKSPACE_VERSION,
      repos: Vec::new(),
      links: Vec::new(),
      suppress: Vec::new(),
      ignore: LinkIgnore::default(),
      link: LinkPolicy::default(),
      artifact: default_artifact(),
      extra: serde_yaml::Mapping::new(),
      base_dir: PathBuf::new(),
    }
  }
}

/// `NAME=PATH` as accepted by `workspace init --repo`.
pub fn parse_repo_spec(spec: &str) -> Result<(String, PathBuf)> {
  let (name, root) = spec
    .split_once('=')
    .with_context(|| format!("--repo expects NAME=PATH, got `{spec}`"))?;
  let name = name.trim();
  let root = root.trim();
  if name.is_empty() || root.is_empty() {
    bail!("--repo expects NAME=PATH, got `{spec}`");
  }
  Ok((name.to_owned(), PathBuf::from(root)))
}

fn valid_name(name: &str) -> bool {
  !name.is_empty()
    && name
      .chars()
      .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

impl WorkspaceConfig {
  /// Walk from `start` to the first `ctxspan.workspace.yaml` / `.yml`.
  pub fn find(start: &Path) -> Option<PathBuf> {
    let start = if start.is_file() {
      start.parent()?.to_path_buf()
    } else {
      start.to_path_buf()
    };
    let mut current = start;
    loop {
      for name in [WORKSPACE_FILE, WORKSPACE_FILE_SHORT] {
        let candidate = current.join(name);
        if candidate.is_file() {
          return Some(candidate);
        }
      }
      if !current.pop() {
        return None;
      }
    }
  }

  pub fn load(path: &Path) -> Result<Self> {
    let content =
      fs::read_to_string(path).with_context(|| format!("read workspace {}", path.display()))?;
    let mut config: Self = serde_yaml::from_str(&content)
      .with_context(|| format!("parse workspace {}", path.display()))?;
    if config.version != WORKSPACE_VERSION {
      bail!(
        "unsupported workspace version {} in {} (expected {WORKSPACE_VERSION})",
        config.version,
        path.display()
      );
    }
    config.validate()?;
    config.resolve_paths(path)?;
    config.validate_roots()?;
    Ok(config)
  }

  /// Minimal file for `workspace init`.
  pub fn minimal(repos: Vec<WorkspaceRepoConfig>) -> Self {
    Self {
      version: WORKSPACE_VERSION,
      repos,
      ..Self::default()
    }
  }

  pub fn repo(&self, name: &str) -> Option<&WorkspaceRepoConfig> {
    self.repos.iter().find(|repo| repo.name == name)
  }

  pub fn write(&self, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
      fs::create_dir_all(parent)
        .with_context(|| format!("create directory {}", parent.display()))?;
    }
    let content = serde_yaml::to_string(self).context("serialize workspace config to YAML")?;
    fs::write(path, content).with_context(|| format!("write workspace {}", path.display()))?;
    Ok(())
  }

  fn resolve_paths(&mut self, yaml_path: &Path) -> Result<()> {
    let base = yaml_path
      .parent()
      .context("workspace path must have a parent directory")?;
    self.base_dir = fs::canonicalize(base).unwrap_or_else(|_| base.to_path_buf());

    self.artifact = join_relative(&self.base_dir, &self.artifact);

    for repo in &mut self.repos {
      let root = join_relative(&self.base_dir, &repo.root);
      if !root.is_dir() {
        bail!(
          "workspace repo `{}` root does not exist: {} (edit {} or run ctxspan init there)",
          repo.name,
          root.display(),
          yaml_path.display()
        );
      }
      repo.root =
        fs::canonicalize(&root).with_context(|| format!("resolve root {}", root.display()))?;
      if let Some(config) = &repo.config {
        let config = join_relative(&self.base_dir, config);
        repo.config = Some(if config.exists() {
          fs::canonicalize(&config)
            .with_context(|| format!("resolve config {}", config.display()))?
        } else {
          config
        });
      }
    }
    Ok(())
  }

  pub fn validate(&self) -> Result<()> {
    if self.repos.is_empty() {
      bail!(
        "workspace has no repos; add `repos:` entries or run `ctxspan workspace init --repo name=path`"
      );
    }
    let mut names = HashSet::new();
    for repo in &self.repos {
      if !valid_name(&repo.name) {
        bail!(
          "invalid workspace repo name `{}`: use lowercase letters, digits, `.`, `_`, `-`",
          repo.name
        );
      }
      if !names.insert(repo.name.as_str()) {
        bail!("duplicate workspace repo name `{}`", repo.name);
      }
    }
    for link in &self.links {
      if !names.contains(link.from_root.as_str()) {
        bail!(
          "workspace link `{}` references unknown from_root `{}`",
          link.kind,
          link.from_root
        );
      }
      if !names.contains(link.to_root.as_str()) {
        bail!(
          "workspace link `{}` references unknown to_root `{}`",
          link.kind,
          link.to_root
        );
      }
      if link.from.trim().is_empty() || link.to.trim().is_empty() {
        bail!("workspace link `{}` has an empty from/to id", link.kind);
      }
      if !(0.0..=1.0).contains(&link.confidence) {
        bail!(
          "workspace link `{}` confidence {} is outside 0..=1",
          link.kind,
          link.confidence
        );
      }
    }
    for suppression in &self.suppress {
      for root in [&suppression.from_root, &suppression.to_root]
        .into_iter()
        .flatten()
      {
        if !names.contains(root.as_str()) {
          bail!(
            "workspace suppress `{}` references unknown root `{}`",
            suppression.id,
            root
          );
        }
      }
    }
    if !(0.0..=1.0).contains(&self.link.min_confidence) {
      bail!(
        "workspace link.min_confidence {} is outside 0..=1",
        self.link.min_confidence
      );
    }
    Ok(())
  }

  /// Resolved root duplicates are a config error, checked after canonicalize.
  pub fn validate_roots(&self) -> Result<()> {
    let mut roots: HashSet<&Path> = HashSet::new();
    for repo in &self.repos {
      if !roots.insert(repo.root.as_path()) {
        bail!(
          "workspace repos resolve to the same root {}; each repo needs its own .ctxspan/graph.db",
          repo.root.display()
        );
      }
    }
    Ok(())
  }
}

fn join_relative(base: &Path, path: &Path) -> PathBuf {
  if path.is_absolute() {
    path.to_path_buf()
  } else {
    base.join(path)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn temp_dir(prefix: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
      "ctxspan-ws-config-{prefix}-{}-{}",
      std::process::id(),
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
  }

  #[test]
  fn parses_repo_spec() {
    let (name, root) = parse_repo_spec("api=./services/api").unwrap();
    assert_eq!(name, "api");
    assert_eq!(root, PathBuf::from("./services/api"));
    assert!(parse_repo_spec("no-equals").is_err());
    assert!(parse_repo_spec("=./x").is_err());
    assert!(parse_repo_spec("api=").is_err());
  }

  #[test]
  fn minimal_config_defaults_and_write_load_roundtrip() {
    let dir = temp_dir("roundtrip");
    let api = dir.join("api");
    let worker = dir.join("worker");
    fs::create_dir_all(&api).unwrap();
    fs::create_dir_all(&worker).unwrap();
    let mut config = WorkspaceConfig::minimal(vec![
      WorkspaceRepoConfig {
        name: "api".to_owned(),
        root: PathBuf::from("./api"),
        config: None,
        package: None,
      },
      WorkspaceRepoConfig {
        name: "worker".to_owned(),
        root: PathBuf::from("./worker"),
        config: None,
        package: Some("@acme/worker".to_owned()),
      },
    ]);
    assert_eq!(config.version, WORKSPACE_VERSION);
    assert!(config.link.http);
    assert!(!config.link.data_include_default);
    assert!(config.ignore.env.iter().any(|name| name == "PORT"));
    config.links.push(ExplicitLink {
      kind: LinkKind::Env,
      from: "env:USER_REGION".to_owned(),
      from_root: "api".to_owned(),
      to: "env:USER_REGION".to_owned(),
      to_root: "worker".to_owned(),
      confidence: 0.9,
      direction: LinkDirection::FromTo,
    });
    let path = dir.join(WORKSPACE_FILE);
    config.write(&path).unwrap();
    let loaded = WorkspaceConfig::load(&path).unwrap();
    assert_eq!(loaded.repos.len(), 2);
    assert_eq!(
      loaded.repo("worker").unwrap().package.as_deref(),
      Some("@acme/worker")
    );
    assert_eq!(loaded.links.len(), 1);
    assert_eq!(loaded.repos[0].root, fs::canonicalize(&api).unwrap());
    let _ = fs::remove_dir_all(&dir);
  }

  #[test]
  fn validates_duplicate_names_and_unknown_link_roots() {
    let config = WorkspaceConfig::minimal(vec![
      WorkspaceRepoConfig {
        name: "api".to_owned(),
        root: PathBuf::from("/tmp/api"),
        config: None,
        package: None,
      },
      WorkspaceRepoConfig {
        name: "api".to_owned(),
        root: PathBuf::from("/tmp/other"),
        config: None,
        package: None,
      },
    ]);
    assert!(config.validate().is_err());

    let mut config = WorkspaceConfig::minimal(vec![WorkspaceRepoConfig {
      name: "api".to_owned(),
      root: PathBuf::from("/tmp/api"),
      config: None,
      package: None,
    }]);
    config.links.push(ExplicitLink {
      kind: LinkKind::Topic,
      from: "topic:user.created".to_owned(),
      from_root: "api".to_owned(),
      to: "topic:user.created".to_owned(),
      to_root: "missing".to_owned(),
      confidence: 1.0,
      direction: LinkDirection::Both,
    });
    assert!(config.validate().is_err());
  }

  #[test]
  fn rejects_unknown_version_and_bad_confidence() {
    let dir = temp_dir("invalid");
    let path = dir.join(WORKSPACE_FILE);
    fs::write(&path, "version: 99\nrepos:\n  - name: api\n    root: .\n").unwrap();
    assert!(WorkspaceConfig::load(&path).is_err());

    let mut config = WorkspaceConfig::minimal(vec![WorkspaceRepoConfig {
      name: "api".to_owned(),
      root: PathBuf::from("/tmp/api"),
      config: None,
      package: None,
    }]);
    config.link.min_confidence = 2.0;
    assert!(config.validate().is_err());
    let _ = fs::remove_dir_all(&dir);
  }
}
