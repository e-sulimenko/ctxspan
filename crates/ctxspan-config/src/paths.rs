//! Paths and filenames for the `.ctxspan/` project directory (like `.cursor/`).

use std::path::{Path, PathBuf};

/// Project metadata directory in the repo root.
pub const CTXSPAN_DIR: &str = ".ctxspan";

/// Config file inside [`CTXSPAN_DIR`].
pub const CONFIG_FILE: &str = "ctxspan.yaml";

/// SQLite graph database inside [`CTXSPAN_DIR`].
pub const GRAPH_DB_FILE: &str = "graph.db";

/// Default config path relative to repo root: `.ctxspan/ctxspan.yaml`.
pub fn default_config_path(repo_root: &Path) -> PathBuf {
  repo_root.join(CTXSPAN_DIR).join(CONFIG_FILE)
}

/// Graph DB lives next to the config file inside `.ctxspan/`.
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
