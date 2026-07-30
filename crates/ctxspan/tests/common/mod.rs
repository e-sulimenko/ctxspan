use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Workspace root (`graph-ai/`).
pub fn repo_root() -> PathBuf {
  PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    .join("../..")
    .canonicalize()
    .expect("resolve repo root")
}

/// Empty directory with its own `.ctxspan/` — graph.db never touches the workspace.
pub fn isolated_work_dir(prefix: &str) -> PathBuf {
  let path = std::env::temp_dir().join(format!(
    "ctxspan-{prefix}-{}-{}",
    std::process::id(),
    SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap()
      .as_nanos()
  ));
  let _ = fs::remove_dir_all(&path);
  fs::create_dir_all(&path).unwrap();
  path
}

pub fn cleanup_work_dir(path: &Path) {
  let _ = fs::remove_dir_all(path);
}
